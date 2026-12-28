// Canonical normalization for folder names with the runner's locked dependencies.
#[path = "normalize_data.rs"]
mod data;

const S_BASE: u32 = 0xAC00;
const L_BASE: u32 = 0x1100;
const V_BASE: u32 = 0x1161;
const T_BASE: u32 = 0x11A7;
const T_COUNT: u32 = 28;
const N_COUNT: u32 = 21 * T_COUNT;
const S_COUNT: u32 = 19 * N_COUNT;

fn decompose(ch: u32, result: &mut Vec<u32>) {
    if (S_BASE..S_BASE + S_COUNT).contains(&ch) {
        let index = ch - S_BASE;
        result.extend([
            L_BASE + index / N_COUNT,
            V_BASE + (index % N_COUNT) / T_COUNT,
        ]);
        if index % T_COUNT != 0 {
            result.push(T_BASE + index % T_COUNT);
        }
    } else if let Ok(index) = data::DECOMPOSE.binary_search_by_key(&ch, |row| row.0) {
        let (_, a, b) = data::DECOMPOSE[index];
        decompose(a, result);
        if b != 0 {
            decompose(b, result);
        }
    } else {
        result.push(ch);
    }
}

fn class(ch: u32) -> u8 {
    data::CLASSES
        .binary_search_by_key(&ch, |row| row.0)
        .ok()
        .map_or(0, |index| data::CLASSES[index].1)
}

fn compose(a: u32, b: u32) -> Option<u32> {
    if (L_BASE..L_BASE + 19).contains(&a) && (V_BASE..V_BASE + 21).contains(&b) {
        return Some(S_BASE + (a - L_BASE) * N_COUNT + (b - V_BASE) * T_COUNT);
    }
    if (S_BASE..S_BASE + S_COUNT).contains(&a)
        && (a - S_BASE) % T_COUNT == 0
        && (T_BASE + 1..T_BASE + T_COUNT).contains(&b)
    {
        return Some(a + b - T_BASE);
    }
    data::COMPOSE
        .binary_search_by_key(&(a, b), |row| (row.0, row.1))
        .ok()
        .map(|index| data::COMPOSE[index].2)
}

pub(in crate::dashboard) fn nfc(text: &str) -> String {
    // Ordinary typed Korean is composed already. None of these can combine with a neighbour.
    let composed = |ch: char| {
        ch.is_ascii()
            || matches!(ch, '\u{ac00}'..='\u{d7a3}' | '\u{4e00}'..='\u{9fff}' | '\u{2010}'..='\u{2027}' | '·')
    };
    if text.chars().all(composed) {
        return text.to_owned();
    }
    let mut scalars = Vec::new();
    for ch in text.chars() {
        decompose(ch as u32, &mut scalars);
    }
    let mut beginning = 0;
    for index in 0..scalars.len() {
        if class(scalars[index]) == 0 {
            scalars[beginning..index].sort_by_key(|&ch| class(ch));
            beginning = index + 1;
        }
    }
    scalars[beginning..].sort_by_key(|&ch| class(ch));

    let mut result = Vec::new();
    let mut starter = None;
    let mut previous = 0;
    for ch in scalars {
        let cc = class(ch);
        if previous == 0 || previous < cc {
            if let Some(index) = starter {
                if let Some(combined) = compose(result[index], ch) {
                    result[index] = combined;
                    continue;
                }
            }
        }
        if cc == 0 {
            starter = Some(result.len());
        }
        result.push(ch);
        previous = cc;
    }
    result.into_iter().filter_map(char::from_u32).collect()
}
