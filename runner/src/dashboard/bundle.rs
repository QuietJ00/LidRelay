//! The complete uploaded project after a run: its sources, the published changes and the
//! original assets, written as one ZIP archive. Nothing is taken from a workspace folder.
use super::files::{job, published_file, regular, sha};
use super::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Seek;

const LIMIT: u64 = 1024 * 1024 * 1024;
const ERROR: &str = "프로젝트 ZIP을 만들 수 없습니다. 결과 파일과 원본 기록을 확인하세요.";

/// Only for a finished run that changed a folder or ZIP the user attached.
pub(super) fn offered(s: &Value, files: &[Value]) -> bool {
    truth(&s["finished"])
        && s["project"] == "소스 폴더"
        && s["info"]["mode"] != "document"
        && s["source_index"].is_null()
        && s["original"].as_object().is_some_and(|m| !m.is_empty())
        && !files.is_empty()
}

enum Body {
    Text(Vec<u8>),
    File(File, u64),
}

struct Entry {
    name: String,
    crc: u32,
    size: u32,
    offset: u32,
}

/// Reads the whole entry once to check it and to learn its checksum.
fn measure(body: &mut Body, expected: Option<&str>) -> Reply<(u32, u32)> {
    match body {
        Body::Text(bytes) => Ok((
            crate::output::crc(0, bytes),
            bytes.len().try_into().map_err(|_| ERROR)?,
        )),
        Body::File(file, size) => {
            let mut digest = Sha256::new();
            let (mut crc, mut total) = (0, 0u64);
            let mut buffer = vec![0; 1024 * 1024];
            loop {
                let n = file.read(&mut buffer).map_err(io_error)?;
                if n == 0 {
                    break;
                }
                crc = crate::output::crc(crc, &buffer[..n]);
                digest.update(&buffer[..n]);
                total += n as u64;
            }
            if total != *size || Some(format!("{:x}", digest.finalize()).as_str()) != expected {
                return Err(ERROR.into());
            }
            file.rewind().map_err(io_error)?;
            Ok((crc, total.try_into().map_err(|_| ERROR)?))
        }
    }
}

fn header(signature: &[u8; 4], central: bool, e: &Entry) -> Vec<u8> {
    let mut out = signature.to_vec();
    let mut short = |v: u16| out.extend(v.to_le_bytes());
    if central {
        short(0x0314); // Made on Unix, so the permissions below apply.
    }
    short(20);
    short(0x0800); // Names are UTF-8.
    short(0); // Stored: assets are already compressed.
    short(0);
    short(0x21); // 1980-01-01, the earliest ZIP date. Runs do not record file dates.
    for v in [e.crc, e.size, e.size] {
        out.extend(v.to_le_bytes());
    }
    out.extend((e.name.len() as u16).to_le_bytes());
    out.extend(0u16.to_le_bytes());
    if central {
        out.extend([0; 6]);
        out.extend((0o100644u32 << 16).to_le_bytes());
        out.extend(e.offset.to_le_bytes());
    }
    out.extend(e.name.as_bytes());
    out
}

pub(super) fn write(base: &Path, req: &Value, output: &mut dyn Write) -> Reply<()> {
    let id = string(&req["id"]);
    let s = state::snapshot(base, id)?;
    let files = files::available_info(base, id, &s);
    if !offered(&s, &files) {
        return Err(ERROR.into());
    }
    let mut bodies: BTreeMap<String, (Body, Option<String>)> = BTreeMap::new();
    for (path, value) in s["original"].as_object().into_iter().flatten() {
        let text = value.as_str().ok_or(ERROR)?;
        bodies.insert(path.clone(), (Body::Text(text.as_bytes().to_vec()), None));
    }
    let assets = job(base, id)?.join("assets");
    for (path, row) in s["source_assets"].as_object().into_iter().flatten() {
        let number = row["id"].as_u64().ok_or(ERROR)?;
        let file = regular(&assets.join(number.to_string())).map_err(|_| ERROR)?;
        let size = row["size"].as_u64().ok_or(ERROR)?;
        bodies.insert(
            path.clone(),
            (Body::File(file, size), Some(string(&row["sha"]).into())),
        );
    }
    // Published changes win. A lost or altered result must not silently become the old file.
    let expected = s["info"]["changes"].as_object().ok_or(ERROR)?;
    for (path, digest) in expected {
        let mut bytes = Vec::new();
        published_file(base, id, path)?
            .take(LIMIT)
            .read_to_end(&mut bytes)
            .map_err(io_error)?;
        if sha(&bytes) != string(digest) {
            return Err(ERROR.into());
        }
        bodies.insert(path.clone(), (Body::Text(bytes), None));
    }
    if bodies.len() > usize::from(u16::MAX) - 1
        || bodies
            .keys()
            .any(|p| !crate::rules::scope(p) || p.len() > 1000)
    {
        return Err(ERROR.into());
    }
    let mut total = 0u64;
    let mut entries = Vec::new();
    for (name, (body, digest)) in &mut bodies {
        let (crc, size) = measure(body, digest.as_deref())?;
        total += u64::from(size);
        if total > LIMIT {
            return Err("프로젝트가 1GB를 넘어 ZIP으로 만들 수 없습니다.".into());
        }
        entries.push(Entry {
            name: name.clone(),
            crc,
            size,
            offset: 0,
        });
    }
    // Everything is checked by now. From here only the connection can fail.
    let mut offset = 0u64;
    for (entry, (body, _)) in entries.iter_mut().zip(bodies.values_mut()) {
        entry.offset = offset.try_into().map_err(|_| ERROR)?;
        let head = header(b"PK\x03\x04", false, entry);
        output.write_all(&head).map_err(io_error)?;
        match body {
            Body::Text(bytes) => output.write_all(bytes).map_err(io_error)?,
            Body::File(file, size) => {
                let copied = io::copy(&mut file.take(*size), output).map_err(io_error)?;
                if copied != *size {
                    return Err(ERROR.into());
                }
            }
        }
        offset += head.len() as u64 + u64::from(entry.size);
    }
    let start = offset;
    for entry in &entries {
        let row = header(b"PK\x01\x02", true, entry);
        output.write_all(&row).map_err(io_error)?;
        offset += row.len() as u64;
    }
    let count = (entries.len() as u16).to_le_bytes();
    let mut end = b"PK\x05\x06\0\0\0\0".to_vec();
    end.extend(count);
    end.extend(count);
    end.extend(((offset - start) as u32).to_le_bytes());
    end.extend((start as u32).to_le_bytes());
    end.extend([0, 0]);
    output.write_all(&end).map_err(io_error)
}
