// A cursor is a line and a UTF-8 byte offset in its sanitized text, never
// a seek into raw input. Keep citations stable when a row spans pages.
use std::io::{BufRead, Read};

pub(crate) struct Page {
    pub text: String,
    pub next_line: Option<u64>,
    pub next_offset: Option<usize>,
}

pub(crate) fn read(
    reader: &mut dyn BufRead,
    from: u64,
    offset: usize,
    limit: usize,
    sanitize: fn(&str, usize) -> String,
) -> Result<Page, String> {
    let mut number = 1;
    let mut rows = Vec::new();
    let mut size = 0;
    let mut consumed = 0;
    let mut bytes = Vec::new();
    let mut carry = Vec::new();
    const IO: &str = "자료를 읽을 수 없습니다.";
    const CURSOR: &str = "잘못된 자료 위치입니다.";
    loop {
        bytes.clear();
        bytes.append(&mut carry);
        reader
            .take(65536)
            .read_until(b'\n', &mut bytes)
            .map_err(|_| IO)?;
        if bytes.is_empty() {
            break;
        }
        let continued =
            bytes.last() != Some(&b'\n') && !reader.fill_buf().map_err(|_| IO)?.is_empty();
        if continued {
            // Look ahead across the I/O boundary before redacting, so that
            // neither an incomplete UTF-8 character nor half a token escapes.
            let mut cut = bytes.len() - 128;
            while bytes[cut] & 0xc0 == 0x80 && cut > 0 {
                cut -= 1;
            }
            if cut == 0 {
                return Err(IO.into());
            }
            if let Some(token) = crate::rules::SECRET_BYTES
                .find_iter(&bytes)
                .find(|m| m.start() < cut && m.end() > cut)
            {
                cut = token.end();
                if cut == bytes.len() || token.as_bytes().starts_with(b"-----BEGIN") {
                    return Err(IO.into());
                }
            }
            carry.extend_from_slice(&bytes[cut..]);
            bytes.truncate(cut);
        }
        if number >= from {
            let decoded = String::from_utf8_lossy(&bytes);
            let clean = sanitize(decoded.trim_end_matches(['\n', '\r']), usize::MAX);
            let start = if number == from { offset } else { 0 };
            if start < consumed + clean.len() || !continued {
                let part = clean.get(start - consumed..).ok_or(CURSOR)?;
                if !rows.is_empty() && (rows.len() >= 160 || size + part.len() > limit || continued)
                {
                    return Ok(Page {
                        text: rows.join("\n"),
                        next_line: Some(number),
                        next_offset: None,
                    });
                }
                let mut end = limit.min(part.len());
                while !part.is_char_boundary(end) {
                    end -= 1;
                }
                rows.push(format!("{number}  {}", &part[..end]));
                size += end;
                if end < part.len() || continued {
                    return Ok(Page {
                        text: rows.join("\n"),
                        next_line: Some(number),
                        next_offset: Some(start + end),
                    });
                }
            }
            consumed += clean.len();
        }
        if !continued {
            number += 1;
            consumed = 0;
        }
    }
    if rows.is_empty() {
        return Err("해당 줄에 추출된 텍스트가 없습니다.".into());
    }
    Ok(Page {
        text: rows.join("\n"),
        next_line: None,
        next_offset: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn split_token_and_exact_buffer_line() {
        let prefix = " ".repeat(65536 - 132);
        let token = format!("ghp_{}", "a".repeat(30));
        let input = format!("{prefix}{token}{}\nend", " ".repeat(98));
        let mut reader = Cursor::new(input.as_bytes());
        let clean = |s: &str, _: usize| {
            crate::rules::SECRET
                .replace_all(s, "[redacted]")
                .into_owned()
        };
        let first = read(&mut reader, 1, 0, 65536, clean).unwrap();
        let offset = first.next_offset.unwrap();
        reader.set_position(0);
        let last = read(&mut reader, 1, offset, 65536, clean).unwrap();
        assert_eq!(
            first.text + last.text.strip_prefix("1  ").unwrap(),
            format!("1  {prefix}[redacted]{}\n2  end", " ".repeat(98))
        );
        assert!(last.next_line.is_none());
    }
}
