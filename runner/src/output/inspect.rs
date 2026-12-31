use super::*;

#[cfg(target_os = "macos")]
mod native;

const MAX_SAMPLES: usize = 8;
const MAX_HTML: usize = 2 * 1024 * 1024;
const INSPECT_MEDIA: &str =
    "csv tsv json jsonl pdf png jpg jpeg webp gif wav mp3 mp4 zip xlsx pptx docx";

#[derive(Default)]
pub(super) struct Inspection {
    pub evidence: String,
    pub samples: Vec<Sample>,
    /// Facts from the files that a picture shows wrongly.
    pub measured: Vec<String>,
    stage: Option<fs::Stage>,
}

pub(super) struct Sample {
    pub id: String,
    pub file: String,
    pub page: Option<usize>,
    pub(super) digest: String,
    pub(super) path: PathBuf,
}

impl Inspection {
    pub fn paths(&self) -> Vec<String> {
        self.samples
            .iter()
            .filter_map(|s| s.path.to_str().map(str::to_owned))
            .collect()
    }

    pub(super) fn add_sample(
        &mut self,
        job: &Path,
        id: String,
        file: &str,
        page: Option<usize>,
        bytes: &[u8],
    ) -> Result<()> {
        if self.samples.len() >= MAX_SAMPLES {
            return Ok(());
        }
        if self.stage.is_none() {
            self.stage = Some(
                fs::Stage::new(job, "layout-review-")
                    .map_err(|e| format!("화면 표본 준비 실패: {e}"))?,
            );
        }
        let stage = self.stage.as_ref().ok_or("Missing preview directory")?;
        let name = format!("{id}.preview.png");
        fs::write(&stage.root, Path::new(&name), bytes)
            .map_err(|e| format!("화면 표본 저장 실패: {e}"))?;
        self.samples.push(Sample {
            id,
            file: file.into(),
            page,
            digest: sha(bytes),
            path: stage.path.join(name),
        });
        Ok(())
    }
}

pub(super) fn visual(name: &str) -> bool {
    word("pdf pptx docx xlsx png jpg jpeg gif webp", &ext(name))
}

fn text(bytes: &[u8]) -> Result<&str> {
    let data = std::str::from_utf8(bytes).map_err(|_| "UTF-8 텍스트 파일이 필요합니다.")?;
    if data.contains('\0') {
        return Err("텍스트 파일에 NUL 바이트가 포함됐습니다.".into());
    }
    Ok(data.strip_prefix('\u{feff}').unwrap_or(data))
}

fn delimited(text: &str, delimiter: u8) -> Result<String> {
    #[derive(Clone, Copy, PartialEq)]
    enum Field {
        Start,
        Plain,
        Quoted,
        Closed,
    }
    let mut field = Field::Start;
    let mut counts = BTreeSet::new();
    let mut rows = 0u64;
    let mut width = 1;
    let mut nonempty = false;
    let mut bytes = text.bytes().peekable();
    while let Some(byte) = bytes.next() {
        if field == Field::Quoted {
            if byte == b'"' {
                field = Field::Closed;
            }
            continue;
        }
        match byte {
            b'"' if field == Field::Start => {
                field = Field::Quoted;
                nonempty = true;
            }
            b'"' if field == Field::Closed => {
                field = Field::Quoted;
            }
            c if c == delimiter => {
                width += 1;
                field = Field::Start;
                nonempty = true;
            }
            b'\r' | b'\n' => {
                if byte == b'\r' && bytes.peek() == Some(&b'\n') {
                    bytes.next();
                }
                rows += 1;
                if nonempty {
                    counts.insert(width);
                }
                width = 1;
                field = Field::Start;
                nonempty = false;
            }
            _ if field == Field::Closed => {
                return Err(format!(
                    "{}행: 닫는 따옴표 뒤에 구분자가 필요합니다.",
                    rows + 1
                ))
            }
            _ => {
                field = Field::Plain;
                nonempty = true;
            }
        }
    }
    if field == Field::Quoted {
        return Err(format!("{}행: 닫는 따옴표가 없습니다.", rows + 1));
    }
    if nonempty {
        rows += 1;
        counts.insert(width);
    }
    if counts.is_empty() {
        return Err("데이터 행이 없습니다.".into());
    }
    Ok(format!(
        "{rows} rows, observed column counts {:?}",
        counts.iter().take(10).collect::<Vec<_>>()
    ))
}

fn html(bytes: &[u8]) -> Result<String> {
    static TAG: LazyLock<regex::Regex> = LazyLock::new(|| {
        re(r#"(?is)<!--.*?-->|<(/?)([a-z][a-z0-9:_-]*)((?:"[^"]*"|'[^']*'|[^<>\x22\x27])*?)>"#)
    });
    static ATTR: LazyLock<regex::Regex> =
        LazyLock::new(|| re(r#"([^\s=/]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s]+)))?"#));
    static CSS_REMOTE: LazyLock<regex::Regex> =
        LazyLock::new(|| re(r#"(?i)@import\b|url\(\s*['"]?(?:https?:|//)"#));
    if bytes.len() > MAX_HTML {
        return Err("Keep each HTML file within 2 MiB.".into());
    }
    let text = text(bytes)?;
    let mut controls = BTreeSet::new();
    let mut behavior = false;
    let mut raw: Option<(&str, usize)> = None;
    for tag in TAG.captures_iter(text) {
        let span = tag.get(0).ok_or("Invalid HTML")?;
        let name = tag
            .get(2)
            .map_or(String::new(), |m| m.as_str().to_ascii_lowercase());
        let closing = tag.get(1).is_some_and(|m| m.as_str() == "/");
        if let Some((kind, start)) = raw {
            if closing && name == kind {
                if kind == "script" {
                    behavior |= !text[start..span.start()].trim().is_empty();
                }
                raw = None;
            }
            continue;
        }
        if name.is_empty() || closing {
            continue;
        }
        if word("iframe object embed base", &name) {
            return Err("Inline all assets. External dependencies are unavailable.".into());
        }
        if word("button input select textarea canvas svg details", &name) {
            controls.insert(name.clone());
        }
        for attr in ATTR.captures_iter(tag.get(3).map_or("", |m| m.as_str())) {
            let key = attr[1].to_ascii_lowercase();
            let value = attr
                .get(2)
                .or_else(|| attr.get(3))
                .or_else(|| attr.get(4))
                .map_or("", |v| v.as_str().trim());
            if value.is_empty() {
                continue;
            }
            if word("src srcset action formaction poster xlink:href data", &key)
                || (key == "href" && name != "a")
            {
                let lower = value.to_ascii_lowercase();
                if !(lower.starts_with("data:") || lower.starts_with('#')) || key == "srcset" {
                    return Err("Inline all assets. External dependencies are unavailable.".into());
                }
            }
            if name == "meta" && key == "http-equiv" && value.eq_ignore_ascii_case("refresh") {
                return Err("HTML redirects are unavailable.".into());
            }
            if key.starts_with("on") {
                behavior = true;
            }
        }
        let kind = match name.as_str() {
            "script" => Some("script"),
            "style" => Some("style"),
            "textarea" => Some("textarea"),
            "title" => Some("title"),
            _ => None,
        };
        if let Some(kind) = kind {
            raw = Some((kind, span.end()));
        }
    }
    if raw.is_some() {
        return Err("Unclosed HTML raw-text element.".into());
    }
    if controls.is_empty() {
        return Err("Missing interactive controls.".into());
    }
    if !behavior && !controls.contains("details") {
        return Err("No interactive behavior found.".into());
    }
    if CSS_REMOTE.is_match(text) {
        return Err("Remote CSS resources are unavailable.".into());
    }
    Ok(format!(
        "Offline controls (static inspection): {}",
        controls.into_iter().collect::<Vec<_>>().join(", ")
    ))
}

fn le16(bytes: &[u8], from: usize) -> Option<usize> {
    Some(u16::from_le_bytes(bytes.get(from..from + 2)?.try_into().ok()?) as usize)
}
fn le32(bytes: &[u8], from: usize) -> Option<usize> {
    Some(u32::from_le_bytes(bytes.get(from..from + 4)?.try_into().ok()?) as usize)
}
fn be32(bytes: &[u8], from: usize) -> Option<usize> {
    Some(u32::from_be_bytes(bytes.get(from..from + 4)?.try_into().ok()?) as usize)
}

fn wav(bytes: &[u8]) -> Option<String> {
    if bytes.get(..4)? != b"RIFF"
        || bytes.get(8..12)? != b"WAVE"
        || le32(bytes, 4)?.checked_add(8)? != bytes.len()
    {
        return None;
    }
    let mut i = 12;
    let mut fmt = None;
    let mut data = None;
    while i < bytes.len() {
        let tag = bytes.get(i..i + 4)?;
        let len = le32(bytes, i + 4)?;
        let chunk = bytes.get(i + 8..i.checked_add(8 + len)?)?;
        if tag == b"fmt " {
            let kind = le16(chunk, 0)?;
            if !matches!(kind, 1 | 3 | 0xfffe) || (kind == 0xfffe && chunk.len() < 40) {
                return None;
            }
            let channels = le16(chunk, 2)?;
            let rate = le32(chunk, 4)?;
            let speed = le32(chunk, 8)?;
            let block = le16(chunk, 12)?;
            let bits = le16(chunk, 14)?;
            if channels == 0
                || rate == 0
                || !(1..=64).contains(&bits)
                || block != channels * bits.div_ceil(8)
                || speed != rate.checked_mul(block)?
            {
                return None;
            }
            if fmt.replace((channels, rate, block)).is_some() {
                return None;
            }
        }
        if tag == b"data" && data.replace(len).is_some() {
            return None;
        }
        i += 8 + len + (len % 2);
    }
    let (channels, rate, block) = fmt?;
    let frames = data? / block;
    (i == bytes.len() && frames > 0 && data? % block == 0)
        .then(|| format!("WAV {channels} channels · {rate} Hz · {frames} frames"))
}

fn mp4(bytes: &[u8]) -> Option<String> {
    let mut i = 0;
    let mut brand = false;
    let mut media = false;
    let mut header = false;
    while i < bytes.len() {
        let len = be32(bytes, i)?;
        let tag = bytes.get(i + 4..i + 8)?;
        let (len, head) = match len {
            0 => (bytes.len() - i, 8),
            1 => (
                usize::try_from(u64::from_be_bytes(
                    bytes.get(i + 8..i + 16)?.try_into().ok()?,
                ))
                .ok()?,
                16,
            ),
            n => (n, 8),
        };
        let end = i.checked_add(len)?;
        if len < head || end > bytes.len() {
            return None;
        }
        let payload = &bytes[i + head..end];
        if tag == b"ftyp" {
            if payload.len() < 8 || payload.len() % 4 != 0 {
                return None;
            }
            brand |= payload.chunks_exact(4).enumerate().any(|(i, b)| {
                i != 1
                    && matches!(
                        b,
                        b"isom"
                            | b"iso2"
                            | b"iso5"
                            | b"iso6"
                            | b"mp41"
                            | b"mp42"
                            | b"avc1"
                            | b"M4A "
                            | b"M4V "
                            | b"dash"
                            | b"MSNV"
                    )
            });
        }
        if tag == b"moov" {
            header |= payload.windows(4).any(|p| p == b"trak");
        }
        if tag == b"mdat" && !payload.is_empty() {
            media = true;
        }
        i = end;
    }
    (i == bytes.len() && brand && media && header).then(|| "MP4 container and track data".into())
}

fn mp3(bytes: &[u8]) -> Option<String> {
    let mut i = 0usize;
    if bytes.starts_with(b"ID3") {
        let size = bytes.get(6..10)?;
        if !matches!(bytes[3], 2..=4) || size.iter().any(|b| *b >= 128) {
            return None;
        }
        i = 10 + size.iter().fold(0usize, |n, &b| (n << 7) + usize::from(b));
        if bytes[3] == 4 && bytes[5] & 0x10 != 0 {
            i += 10;
        }
    }
    let mut frames = 0;
    while i < bytes.len() {
        if bytes.len() - i == 128 && bytes[i..].starts_with(b"TAG") {
            i += 128;
            break;
        }
        let h = be32(bytes, i)?;
        if h >> 21 != 0x7ff || (h >> 17) & 3 != 1 {
            return None;
        }
        let version = (h >> 19) & 3;
        if version == 1 {
            return None;
        }
        let index = (h >> 12) & 15;
        let bitrates = if version == 3 {
            [
                0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0,
            ]
        } else {
            [
                0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0,
            ]
        };
        let bitrate = bitrates[index];
        let rate = *[44_100, 48_000, 32_000].get((h >> 10) & 3)?
            / (if version == 3 {
                1
            } else if version == 2 {
                2
            } else {
                4
            });
        if bitrate == 0 {
            return None;
        }
        let frame = (if version == 3 { 144_000 } else { 72_000 }) * bitrate / rate + ((h >> 9) & 1);
        i = i.checked_add(frame)?;
        if i > bytes.len() {
            return None;
        }
        frames += 1;
    }
    (i == bytes.len() && frames > 0).then(|| format!("MP3 {frames} frames"))
}

fn png_structure(bytes: &[u8]) -> Result<()> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("Invalid PNG header".into());
    }
    let mut at = 8usize;
    let mut image = false;
    while at + 12 <= bytes.len() {
        let length = be32(bytes, at).ok_or("Invalid PNG chunk")?;
        let end = at
            .checked_add(12 + length)
            .filter(|&n| n <= bytes.len())
            .ok_or("Truncated PNG chunk")?;
        let ty = &bytes[at + 4..at + 8];
        if at == 8 && (ty != b"IHDR" || length != 13) {
            return Err("Invalid PNG dimensions".into());
        }
        if archive::crc(&bytes[at + 4..end - 4]) as usize
            != be32(bytes, end - 4).ok_or("Invalid PNG checksum")?
        {
            return Err("PNG checksum mismatch".into());
        }
        if ty == b"IDAT" && length > 0 {
            image = true;
        }
        if ty == b"IEND" && length == 0 && end == bytes.len() && image {
            return Ok(());
        }
        at = end;
    }
    Err("Missing PNG data or end marker".into())
}

#[cfg(target_os = "macos")]
fn image(bytes: &[u8], format: &str, preview: bool) -> Result<(String, Option<Vec<u8>>)> {
    if format == "png" {
        png_structure(bytes)?;
    }
    if word("jpg jpeg", format)
        && (!bytes.starts_with(b"\xff\xd8") || !bytes.ends_with(b"\xff\xd9"))
    {
        return Err("Invalid or truncated JPEG".into());
    }
    if format == "gif" && bytes.last() != Some(&0x3b) {
        return Err("Invalid or truncated GIF".into());
    }
    if format == "webp"
        && (!bytes.starts_with(b"RIFF")
            || bytes.get(8..12) != Some(b"WEBP")
            || le32(bytes, 4).and_then(|n| n.checked_add(8)) != Some(bytes.len()))
    {
        return Err("Invalid WebP container".into());
    }
    native::image(bytes, format, preview)
}
#[cfg(not(target_os = "macos"))]
fn image(_bytes: &[u8], _format: &str, _preview: bool) -> Result<(String, Option<Vec<u8>>)> {
    Err("Image decoder unavailable on this host".into())
}

struct Pdf {
    text: Vec<String>,
    images: Vec<(usize, Vec<u8>)>,
    blank: Vec<usize>,
    edges: Vec<usize>,
}

#[cfg(target_os = "macos")]
fn pdf(bytes: &[u8], focus: &[usize], allocation: usize) -> Result<Pdf> {
    if !bytes.starts_with(b"%PDF-")
        || !bytes[bytes.len().saturating_sub(1024)..]
            .windows(5)
            .any(|c| c == b"%%EOF")
    {
        return Err("Invalid or truncated PDF".into());
    }
    let document = native::Pdf::new(bytes)?;
    let n = document.len();
    if !(1..=300).contains(&n) {
        return Err("PDF 페이지 수를 확인하세요. 최대 300페이지입니다.".into());
    }
    let mut inspected = Pdf {
        text: Vec::new(),
        images: Vec::new(),
        blank: Vec::new(),
        edges: Vec::new(),
    };
    let mut left = 8_000_000;
    for page in 1..=n {
        let (blank, _, edge) = document.render(page, false)?;
        if edge {
            inspected.edges.push(page)
        }
        if blank {
            inspected.blank.push(page);
        }
        let text = document.text(page, left)?;
        left -= text.len();
        if SECRET.is_match(text.as_bytes()) {
            return Err("PDF에 민감정보가 포함됐습니다.".into());
        }
        inspected.text.push(text);
    }
    if inspected.blank.len() == n {
        return Err("PDF has no visible content".into());
    }
    let mut candidates = focus.to_vec();
    candidates.push(1);
    candidates.extend(inspected.edges.iter().take(2));
    for pattern in [
        "그림 미판독|회로도 누락|missing diagram",
        "회로|데이터패스|circuit|datapath",
        "타이밍|포워딩|load.use|timing",
        "캐시|cache",
    ] {
        let topic = re(&format!("(?i){pattern}"));
        if let Some(page) = inspected.text.iter().enumerate().find_map(|(i, t)| {
            (!candidates.contains(&(i + 1)) && topic.is_match(t)).then_some(i + 1)
        }) {
            candidates.push(page);
        }
    }
    if n > 4 {
        candidates.splice(focus.len() + 1..focus.len() + 1, [n, n / 2 + 1]);
    }
    candidates.extend([n / 2 + 1, n, n / 4 + 1, 3 * n / 4 + 1]);
    candidates.extend(1..=n);
    let mut visited = BTreeSet::new();
    for page in candidates
        .into_iter()
        .filter(|p| (1..=n).contains(p) && visited.insert(*p))
        .take(allocation)
    {
        inspected
            .images
            .push((page, document.render(page, true)?.1));
    }
    Ok(inspected)
}
#[cfg(not(target_os = "macos"))]
fn pdf(_bytes: &[u8], _focus: &[usize], _allocation: usize) -> Result<Pdf> {
    Err("PDF decoder unavailable on this host".into())
}

pub(super) fn validate_artifact(name: &str, bytes: &[u8], allow_image_bleed: bool) -> Result<()> {
    match ext(name).as_str() {
        "pdf" => {
            pdf(bytes, &[], 0)?;
        }
        format @ ("docx" | "pptx" | "xlsx") => {
            archive::validate(bytes, format, allow_image_bleed)?;
        }
        "md" | "txt" => {
            if text(bytes)?.trim().is_empty() {
                return Err("Output is empty".into());
            }
        }
        _ => return Err("Unsupported document format".into()),
    }
    Ok(())
}

pub(super) fn outputs(
    job: &Path,
    s: &mut Value,
    names: &[String],
    files: &Files,
) -> Result<Inspection> {
    static QUESTION: LazyLock<regex::Regex> =
        LazyLock::new(|| re(r"(?m)^\s*(문제|해설)\s*([0-9]+)"));
    static SAMPLE_ID: LazyLock<regex::Regex> =
        LazyLock::new(|| re(r"\Afile([0-9]+)\.pdf\.p([0-9]+)\z"));
    let mut inspected = Inspection::default();
    let mut evidence = Vec::new();
    let media: Vec<_> = names
        .iter()
        .filter(|n| word(INSPECT_MEDIA, &ext(n)))
        .collect();
    let visual_count = media
        .iter()
        .filter(|n| word("pdf png jpg jpeg webp gif", &ext(n)))
        .count()
        .max(1);
    let allocation = (MAX_SAMPLES / visual_count).max(1);
    let budget = 36_000 / media.len().max(1);
    let previous_media = rows(&s["review_media"]);
    let mut focus = BTreeMap::<&str, Vec<usize>>::new();
    for id in strings(&s["info"]["visual_review"]["recheck"]) {
        if let Some(c) = SAMPLE_ID.captures(id) {
            if let (Ok(i), Ok(p)) = (c[1].parse::<usize>(), c[2].parse::<usize>()) {
                if let Some(name) = previous_media.get(i).and_then(Value::as_str) {
                    focus.entry(name).or_default().push(p);
                }
            }
        }
    }
    for issue in strings(&s["info"]["review_fixes"]) {
        for name in &media {
            if ext(name) != "pdf" {
                continue;
            }
            if let Some((page, _)) = issue
                .strip_prefix(name.as_str())
                .and_then(|t| t.strip_prefix(' '))
                .and_then(|t| t.split_once("쪽"))
            {
                if let Ok(page) = page.parse::<usize>() {
                    focus.entry(name).or_default().push(page);
                }
            }
        }
    }
    let mut repair_context = BTreeMap::new();
    let mut questions = BTreeSet::new();
    let mut solutions = BTreeSet::new();
    let count = s["deliverables"]["questions"].as_u64().unwrap_or(0);
    if count > 500 {
        return Err("Invalid requested question count".into());
    }
    for (index, name) in media.iter().enumerate() {
        let bytes = &files[*name];
        let format = ext(name);
        let id = format!("file{index}.{format}");
        let result = (|| {
            if bytes.is_empty() {
                return Err("empty output".into());
            }
            match format.as_str() {
                "json" => {
                    let value: Value = serde_json::from_str(text(bytes)?).map_err(|e| {
                        format!("Invalid JSON: line {} column {}", e.line(), e.column())
                    })?;
                    let kind = match value {
                        Value::Object(_) => "object",
                        Value::Array(_) => "array",
                        Value::String(_) => "string",
                        Value::Bool(_) => "boolean",
                        Value::Number(_) => "number",
                        Value::Null => "null",
                    };
                    Ok(format!("JSON {kind}"))
                }
                "jsonl" => {
                    let mut count = 0;
                    for (n, line) in text(bytes)?.lines().enumerate() {
                        if line.trim().is_empty() {
                            continue;
                        }
                        serde_json::from_str::<Value>(line).map_err(|e| {
                            format!("Invalid JSONL line {} column {}", n + 1, e.column())
                        })?;
                        count += 1;
                    }
                    if count == 0 {
                        return Err("JSONL has no records".into());
                    }
                    Ok(format!("JSONL {count} records"))
                }
                "csv" | "tsv" => {
                    delimited(text(bytes)?, if format == "csv" { b',' } else { b'\t' })
                }
                "wav" => wav(bytes).ok_or("Invalid or empty WAV".into()),
                "mp3" => mp3(bytes).ok_or("Invalid or unsupported MP3 stream".into()),
                "mp4" => mp4(bytes).ok_or("Invalid or unsupported MP4 container".into()),
                "pptx" | "docx" | "xlsx" if s["kind"] == "agent" => {
                    let mut note = archive::validate(bytes, &format, false)?;
                    inspected.measured.extend(
                        note.lines()
                            .filter(|line| line.starts_with(archive::TABLES))
                            .map(|line| format!("{name}: {line}")),
                    );
                    let base = job.parent().and_then(Path::parent).unwrap_or(job);
                    match crate::pipeline::office_images(base, job, s, &format, bytes) {
                        Ok(preview) => {
                            for (part, image) in preview.images {
                                inspected.add_sample(
                                    job,
                                    format!("{id}.{part}"),
                                    name,
                                    None,
                                    &image,
                                )?;
                            }
                            note.push_str(&format!("\nApproximate preview: {}", preview.note));
                        }
                        Err(_) => {
                            crate::check(base, s)?;
                            note.push_str("\nThe screen was not rendered on this Mac.");
                        }
                    }
                    Ok(note)
                }
                "zip" | "pptx" | "docx" | "xlsx" => archive::validate(bytes, &format, false),
                "pdf" => {
                    let allocation = allocation.min(MAX_SAMPLES - inspected.samples.len());
                    let data = pdf(
                        bytes,
                        focus.get(name.as_str()).map_or(&[], Vec::as_slice),
                        allocation,
                    )?;
                    let mut note = format!(
                        "{} rendered pages · possible edge clipping: {:?} · blank pages: {:?}",
                        data.text.len(),
                        data.edges.iter().take(10).collect::<Vec<_>>(),
                        data.blank.iter().take(10).collect::<Vec<_>>()
                    );
                    let per_page = (budget / data.text.len().max(1)).max(1);
                    for (i, text) in data.text.iter().enumerate() {
                        if count > 0 {
                            for c in QUESTION.captures_iter(text) {
                                if let Ok(n) = c[2].parse::<u64>() {
                                    if &c[1] == "문제" {
                                        questions.insert(n);
                                    } else {
                                        solutions.insert(n);
                                    }
                                }
                            }
                        }
                        use std::fmt::Write as _;
                        let _ = write!(note, "\np.{} {}", i + 1, clean(text, per_page));
                    }
                    for (page, bytes) in data.images {
                        inspected.add_sample(
                            job,
                            format!("{id}.p{page}"),
                            name,
                            Some(page),
                            &bytes,
                        )?;
                        repair_context
                            .insert(format!("{name} {page}쪽"), clean(&data.text[page - 1], 900));
                    }
                    Ok(note)
                }
                _ => {
                    let (note, preview) =
                        image(bytes, &format, inspected.samples.len() < MAX_SAMPLES)?;
                    if let Some(preview) = preview {
                        inspected.add_sample(job, id, name, None, &preview)?;
                    }
                    Ok(note)
                }
            }
        })()
        .map_err(|err: String| {
            format!("결과 파일 열기 검증 실패 · {name}: {}", clean(&err, 500))
        })?;
        evidence.push(format!("{name}: {}", clean(&result, budget)));
    }
    for (label, found, required) in [
        ("문제", &questions, count > 0),
        ("해설", &solutions, s["deliverables"]["solutions"] == true),
    ] {
        if required {
            let missing: Vec<_> = (1..=count)
                .filter(|n| !found.contains(n))
                .take(20)
                .collect();
            if !missing.is_empty() {
                return Err(format!("PDF {label} 번호 누락: {missing:?}"));
            }
        }
    }
    for name in names.iter().filter(|n| !word(INSPECT_MEDIA, &ext(n))) {
        let bytes = &files[name];
        let content = text(bytes).map_err(|err| format!("{name}: {err}"))?;
        // An empty __init__.py is a normal Python package marker.
        if content.trim().is_empty() && name.rsplit('/').next() != Some("__init__.py") {
            return Err(format!("{name}: 결과 파일이 비어 있습니다."));
        }
        if ext(name) == "html"
            && s["artifact"]["name"] == *name
            && s["artifact"]["sha"] == sha(bytes)
            && s["artifact"]["run"] == s["info"]["run_id"]
        {
            evidence.push(format!(
                "{} offline browser (untrusted): {}",
                name, s["artifact"]["report"]
            ));
        }
        if ext(name) == "html" && s["kind"] == "agent" && s["model_policy"]["solo"].is_null() {
            for (i, image) in crate::pipeline::artifact_images(job, s, name, bytes)
                .iter()
                .enumerate()
            {
                inspected.add_sample(
                    job,
                    format!("file{}.html.view{}", inspected.samples.len() + 1, i + 1),
                    name,
                    None,
                    image,
                )?;
            }
        }
        if ext(name) == "html" && s["deliverables"]["interactive"] == true {
            evidence.push(format!(
                "{name}: {}",
                html(bytes).map_err(|err| format!("{name}: {err}"))?
            ));
        } else {
            evidence.push(format!(
                "{name}: UTF-8 text opened · language syntax and runtime not checked"
            ));
        }
    }
    let unchanged: Vec<_> = inspected
        .samples
        .iter()
        .filter_map(|sample| {
            let key = page_key(sample)?;
            (s["repair_pages"][&key] == sample.digest).then_some(key)
        })
        .collect();
    if !unchanged.is_empty()
        && !truth(&s["unchanged_retry"])
        && !truth(&s["page_retry"])
        && cycle(s).saturating_add(1) < max_cycles(s)
    {
        s["page_retry"] = json!(true);
        return Err(format!(
            "수정 대상 화면이 그대로입니다. 원본을 수정하고 다시 생성한 뒤 확인하세요. {}",
            unchanged.join(", ")
        ));
    }
    remove(s, "page_retry");
    s["review_media"] = json!(media);
    if repair_context.is_empty() {
        remove(s, "repair_context");
    } else {
        s["repair_context"] = json!(repair_context);
    }
    inspected.evidence = evidence.join("\n");
    Ok(inspected)
}

impl Inspection {
    /// Files that have a layout but no picture. They must not count as seen.
    pub fn unseen<'a>(&self, files: &'a Files) -> Vec<&'a str> {
        files
            .keys()
            .filter(|name| visual(name) && !self.samples.iter().any(|s| s.file == **name))
            .map(String::as_str)
            .collect()
    }
    /// Every picture is an Office preview, so one reviewer can judge layout and content together.
    pub fn office_only(&self) -> bool {
        !self.samples.is_empty()
            && self
                .samples
                .iter()
                .all(|s| word("pptx docx xlsx", &ext(&s.file)))
    }
    pub fn has_picture_of(&self, formats: &str) -> bool {
        self.samples.iter().any(|s| word(formats, &ext(&s.file)))
    }
}

fn page_key(sample: &Sample) -> Option<String> {
    sample.page.map(|p| format!("{}.p{p}", sample.file))
}

pub(super) fn record_recheck(s: &mut Value, inspection: &Inspection) {
    let pages: BTreeMap<_, _> = inspection
        .samples
        .iter()
        .filter(|sample| strings(&s["info"]["visual_review"]["recheck"]).any(|id| id == sample.id))
        .filter_map(|sample| page_key(sample).map(|key| (key, &sample.digest)))
        .collect();
    s["repair_pages"] = json!(pages);
    let needed: Vec<_> = strings(&s["info"]["review_fixes"])
        .map(str::to_owned)
        .collect();
    if let Some(context) = s["repair_context"].as_object_mut() {
        context.retain(|key, _| {
            needed.iter().any(|issue| {
                issue
                    .strip_prefix(key)
                    .is_some_and(|prefix| prefix.starts_with(' '))
            })
        });
        if context.is_empty() {
            remove(s, "repair_context");
        }
    }
}
