//! Query-projected sparse vectors over authenticated, in-scope extracts only.
//! No third party embedding service or index shared between projects.
use super::*;
use std::collections::HashMap;
fn terms(line: &str) -> Vec<String> {
    let mut result = Vec::new();
    for word in line.split(|c: char| !c.is_alphanumeric()) {
        let word = word.to_lowercase();
        if word.len() < 2 || word.len() > 128 {
            continue;
        }
        if !word.is_ascii() {
            let chars: Vec<_> = word.chars().collect();
            for pair in chars.windows(2) {
                result.push(pair.iter().collect())
            }
        }
        result.push(word)
    }
    result
}
pub(super) fn search(job: &Path, items: &[Value], query: &str) -> Vec<Value> {
    let mut vocab = HashMap::new();
    for term in terms(&query.chars().take(2400).collect::<String>())
        .into_iter()
        .take(128)
    {
        let i = vocab.len();
        vocab.entry(term).or_insert(i);
    }
    if vocab.is_empty() {
        return vec![];
    }
    let mut df = vec![0usize; vocab.len()];
    let mut matches = vec![];
    let mut remaining = 8usize << 20;
    let mut count = 0usize;
    let mut extracts = Vec::new();
    let mut reserved = 0usize;
    let sample = (16000 / items.len().max(1)).clamp(1, 100);
    // Budget only real bytes. A missing extract or a short note should not
    // hide the tail of a document that otherwise fits within the search limit.
    let allowance = (remaining / items.len().max(1)).min(32 * 1024);
    let reservations: Vec<_> = items
        .iter()
        .map(|item| {
            let id = text(&item["id"]);
            if !reference_id(id) {
                return 0;
            }
            if item["stored"].is_string() {
                open_regular(&job.join("refs").join(id), false)
                    .ok()
                    .and_then(|file| file.metadata().ok())
                    .map_or(0, |m| m.len().min(allowance as u64) as usize)
            } else {
                text(&item["text"]).len().min(allowance)
            }
        })
        .collect();
    let mut later_bytes: usize = reservations.iter().sum();
    for (item, reserved_bytes) in items.iter().zip(reservations) {
        later_bytes -= reserved_bytes;
        let id = text(&item["id"]);
        if remaining == 0 {
            break;
        }
        if !reference_id(id) {
            continue;
        }
        let mut buf = Vec::new();
        let cap = remaining.saturating_sub(later_bytes).min(512 * 1024);
        if cap == 0 {
            continue;
        }

        if item["stored"].is_string() {
            let Ok(file) = open_regular(&job.join("refs").join(id), false) else {
                continue;
            };
            if file.metadata().map_or(true, |m| m.len() > cap as u64) {
                if let Ok(source) = verify_extract(job, item) {
                    if source.take(cap as u64).read_to_end(&mut buf).is_err() {
                        continue;
                    }
                } else {
                    continue;
                }
            } else if file.take(cap as u64 + 1).read_to_end(&mut buf).is_err()
                || sha(&buf) != text(&item["stored"])
            {
                continue;
            }
        } else if let Some(t) = item["text"].as_str() {
            buf.extend_from_slice(&t.as_bytes()[..t.len().min(cap)])
        }
        remaining = remaining.saturating_sub(buf.len());
        // Only reserve rows that can actually be searched. Empty or unreadable
        // attachments must not displace the last rows of a preceding document.
        let content = String::from_utf8_lossy(&buf);
        let rows = content
            .lines()
            .filter(|line| !line.trim().is_empty())
            .take(sample)
            .count();
        if rows > 0 {
            reserved += rows;
            extracts.push((id, buf, rows));
            if reserved >= 16000 {
                break;
            }
        }
    }
    for (id, buf, rows) in extracts {
        reserved -= rows;
        let line_stop = 16000 - reserved;
        for (n, line) in String::from_utf8_lossy(&buf).lines().enumerate() {
            if count >= line_stop {
                break;
            }
            if line.trim().is_empty() {
                continue;
            }
            count += 1;
            // Wide CSV rows and text extracted from slides can be one long line.
            // Score only one excerpt per line so overlapping windows cannot inflate df.
            let mut best = None;
            let mut tail = line;
            let mut best_len = 0;
            loop {
                let end = tail.char_indices().nth(560).map_or(tail.len(), |(i, _)| i);
                let body = &tail[..end];
                let mut hits = terms(body)
                    .into_iter()
                    .filter_map(|t| vocab.get(&t).copied())
                    .collect::<Vec<_>>();
                hits.sort_unstable();
                hits.dedup();
                if hits.len() > best_len {
                    best_len = hits.len();
                    best = Some((hits, body.to_owned()));
                }
                if end == tail.len() || best_len == vocab.len() {
                    break;
                }
                // Overlap by the maximum indexed word length.
                tail = &tail[body.char_indices().nth(432).unwrap().0..];
            }
            let Some((hits, body)) = best else {
                continue;
            };
            for &i in &hits {
                df[i] += 1
            }
            matches.push((hits, id, n + 1, body));
        }
    }
    let mut scored: Vec<_> = matches
        .into_iter()
        .map(|(hits, id, n, body)| {
            let score = hits
                .iter()
                .map(|&i| ((count + 1) as f64 / (df[i] + 1) as f64).ln_1p())
                .sum::<f64>()
                / (1. + body.len() as f64 / 1200.);
            (score, id, n, body)
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut seen = std::collections::HashSet::new();
    scored
        .into_iter()
        .filter(|row| seen.insert(row.3.trim().to_owned()))
        .take(5)
        .map(|(_, id, line, body)| json!({"id":id,"line":line,"excerpt":clean(&body,560)}))
        .collect()
}
#[test]
fn korean_line_retrieval_checks_digest_and_deduplicates() {
    let rows = [
        json!({"id":"R2","text":"other\n캐시 용량\n캐시 용량"}),
        json!({"id":"R3","stored":"bad","text":"캐시 용량"}),
    ];
    let hits = search(Path::new("."), &rows, "캐시의 용량은?");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["line"], 2);
    assert!(search(Path::new("."), &rows, "absent").is_empty());
}

#[test]
fn retrieval_late_column_and_late_file() {
    let long = "가,".repeat(700) + "특별검산";
    let rows = [json!({"id":"R1","text":long})];
    let hits = search(Path::new("."), &rows, "특별검산");
    assert!(hits
        .iter()
        .any(|h| h["line"] == 1 && text(&h["excerpt"]).contains("특별검산")));

    let rows = [
        json!({"id":"R1","text":"data\n".repeat(16001)}),
        json!({"id":"R2","text":"data\n특별검산"}),
    ];
    let hits = search(Path::new("."), &rows, "특별검산");
    assert!(hits.iter().any(|h| h["id"] == "R2" && h["line"] == 2));
}

#[test]
fn empty_attachment_does_not_displace_last_row() {
    let rows = [
        json!({"id":"R1","text":"a\n".repeat(15999)+"finalmatch"}),
        json!({"id":"R2","text":"  "}),
        json!({"id":"R3","stored":"missing"}),
    ];
    let hits = search(Path::new("."), &rows, "finalmatch");
    assert_eq!(hits[0]["line"], 16000);
}

#[test]
fn empty_attachment_does_not_displace_last_bytes() {
    let padding = " ".repeat(512 * 1024 - 16);
    let mut rows: Vec<_> = (1..=15)
        .map(|n| json!({"id":format!("R{n}"),"text":format!("{padding}a")}))
        .collect();
    rows.push(json!({"id":"R16","text":format!("{padding}targetvalue")}));
    rows.push(json!({"id":"R17","text":""}));
    rows.push(json!({"id":"R18","stored":"missing"}));
    let hits = search(Path::new("."), &rows, "targetvalue");
    assert!(hits.iter().any(|h| h["id"] == "R16"));
}
