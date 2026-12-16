use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use crate::hid_util::physical_id_hash;
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

const CARD_PATH: &str =
    r"Packages\Microsoft.YourPhone_8wekyb3d8bbwe\LocalState\StartMenu\StartMenuCompanion.json";
const MAX_CARD_BYTES: u64 = 256 * 1024;

enum Json {
    Text(String),
    Object(BTreeMap<String, Json>),
    Array(Vec<Json>),
    Scalar,
}

impl Json {
    fn parse(input: &mut &str, depth: u8) -> Option<Self> {
        if depth >= 32 {
            return None;
        }
        *input = input.trim_start();
        match input.as_bytes().first()? {
            b'"' => read_string(input).map(Self::Text),
            b'{' => {
                *input = input[1..].trim_start();
                let mut entries = BTreeMap::new();
                if take(input, '}') {
                    return Some(Self::Object(entries));
                }
                loop {
                    let key = read_string(input)?;
                    if !take(input, ':') {
                        return None;
                    }
                    if entries
                        .insert(key, Self::parse(input, depth + 1)?)
                        .is_some()
                    {
                        return None;
                    }
                    if take(input, '}') {
                        return Some(Self::Object(entries));
                    }
                    if !take(input, ',') {
                        return None;
                    }
                }
            }
            b'[' => {
                *input = input[1..].trim_start();
                let mut values = Vec::new();
                if take(input, ']') {
                    return Some(Self::Array(values));
                }
                loop {
                    values.push(Self::parse(input, depth + 1)?);
                    if take(input, ']') {
                        return Some(Self::Array(values));
                    }
                    if !take(input, ',') {
                        return None;
                    }
                }
            }
            _ => {
                let end = input
                    .find(|c: char| c.is_ascii_whitespace() || matches!(c, ',' | ']' | '}'))
                    .unwrap_or(input.len());
                let token = &input[..end];
                if !matches!(token, "null" | "false" | "true")
                    && (!token.starts_with(|c: char| c == '-' || c.is_ascii_digit())
                        || !token.parse::<f64>().is_ok_and(f64::is_finite))
                {
                    return None;
                }
                *input = &input[end..];
                Some(Self::Scalar)
            }
        }
    }

    fn text<'a>(object: &'a BTreeMap<String, Self>, name: &str) -> Option<&'a str> {
        match object.get(name)? {
            Self::Text(value) => Some(value),
            _ => None,
        }
    }
}

fn take(input: &mut &str, character: char) -> bool {
    *input = input.trim_start();
    if let Some(rest) = input.strip_prefix(character) {
        *input = rest.trim_start();
        true
    } else {
        false
    }
}

fn read_string(input: &mut &str) -> Option<String> {
    *input = input.strip_prefix('"')?;
    let mut text = String::new();
    loop {
        let c = input.chars().next()?;
        *input = &input[c.len_utf8()..];
        match c {
            '"' => return Some(text),
            '\\' => {
                let escape = input.as_bytes().first().copied()?;
                *input = input.get(1..)?;
                text.push(match escape {
                    b'"' => '"',
                    b'\\' => '\\',
                    b'/' => '/',
                    b'b' => '\u{8}',
                    b'f' => '\u{C}',
                    b'n' => '\n',
                    b'r' => '\r',
                    b't' => '\t',
                    b'u' => unicode_escape(input)?,
                    _ => return None,
                });
            }
            '\0'..='\u{1f}' => return None,
            _ => text.push(c),
        }
    }
}

fn unicode_escape(input: &mut &str) -> Option<char> {
    let unit = u16::from_str_radix(input.get(..4)?, 16).ok()?;
    *input = &input[4..];
    if (0xD800..=0xDBFF).contains(&unit) {
        *input = input.strip_prefix("\\u")?;
        let low = u16::from_str_radix(input.get(..4)?, 16).ok()?;
        *input = &input[4..];
        char::decode_utf16([unit, low]).next()?.ok()
    } else {
        char::from_u32(u32::from(unit))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Locale {
    En,
    Ja,
}

fn tooltip(value: &str, locale: Locale) -> Option<(u8, ChargeStatus)> {
    let (prefix, expected) = match locale {
        Locale::En => ("Battery ", " remaining"),
        Locale::Ja => ("バッテリー 残量 ", ""),
    };
    let (digits, tail) = value.strip_prefix(prefix)?.split_once('%')?;
    if digits.is_empty() || digits.len() > 3 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let percent: u8 = digits.parse().ok()?;
    if percent > 100 {
        return None;
    }
    let state = match (locale, tail) {
        (Locale::En, " remaining, charging") => {
            if percent == 100 {
                ChargeStatus::Full
            } else {
                ChargeStatus::Charging
            }
        }
        (Locale::En, rest) if rest == expected => ChargeStatus::Discharging,
        (Locale::Ja, rest) if rest == expected => ChargeStatus::Unknown,
        _ => return None,
    };
    Some((percent, state))
}

fn collect(node: &Json, locale: Locale, values: &mut Vec<(u8, ChargeStatus)>) {
    let object = match node {
        Json::Object(object) => object,
        Json::Array(nodes) => {
            for child in nodes {
                collect(child, locale, values);
            }
            return;
        }
        _ => return,
    };
    if Json::text(object, "type").is_some_and(|kind| {
        !matches!(
            kind,
            "AdaptiveCard" | "Container" | "ColumnSet" | "Column" | "TextBlock" | "Image"
        )
    }) {
        return;
    }
    if let Some(reading) = Json::text(object, "tooltip").and_then(|text| tooltip(text, locale))
        && Json::text(object, "text").is_none_or(|text| text == format!("{}%", reading.0))
    {
        values.push(reading);
    }
    for field in ["body", "items", "columns"] {
        if let Some(child) = object.get(field) {
            collect(child, locale, values);
        }
    }
}

fn parse_card(mut input: &str) -> Option<(String, u8, ChargeStatus)> {
    input = input.trim_start_matches('\u{FEFF}');
    let card = Json::parse(&mut input, 0)?;
    if !input.trim().is_empty() {
        return None;
    }
    let Json::Object(root) = &card else {
        return None;
    };
    let speak = Json::text(root, "speak")?;
    let (locale, name) = [
        (Locale::En, " - Connected to your PC"),
        (Locale::Ja, " - PC に接続しました"),
    ]
    .into_iter()
    .find_map(|(locale, suffix)| Some((locale, speak.strip_suffix(suffix)?.trim())))?;
    if name.is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
        return None;
    }
    let mut values = Vec::new();
    collect(&card, locale, &mut values);
    let first = *values.first()?;
    values
        .iter()
        .all(|value| *value == first)
        .then(|| (name.to_owned(), first.0, first.1))
}

pub(super) fn poll() -> Option<DeviceBattery> {
    let path = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(CARD_PATH);
    let file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    let age = SystemTime::now()
        .duration_since(metadata.modified().ok()?)
        .ok()?;
    if metadata.len() > MAX_CARD_BYTES || age > Duration::from_secs(3 * 3600) {
        return None;
    }
    let mut input = String::new();
    file.take(MAX_CARD_BYTES + 1)
        .read_to_string(&mut input)
        .ok()?;
    if input.len() as u64 > MAX_CARD_BYTES {
        return None;
    }
    let (name, percent, status) = parse_card(&input)?;
    Some(DeviceBattery {
        id: format!("phonelink:{:016x}", physical_id_hash(&name)),
        name,
        kind: DeviceKind::Phone,
        connection: ConnectionType::PhoneLink,
        percent: Some(percent),
        status,
        container_id: None,
        eta_minutes: None,
        since_charge_mins: None,
        battery_parts: None,
        history_points: Vec::new(),
        last_seen: Instant::now(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_reads_connected_card_battery_and_decodes_names() {
        let json = r#"{"type":"AdaptiveCard","speak":"Phone \uD83D\uDCF1 - Connected to your PC","body":[{"type":"Image","tooltip":"Battery 42% remaining, charging"}],"actions":[{"tooltip":"Battery 4% remaining"}]}"#;
        let (name, percent, status) = parse_card(json).unwrap();
        assert_eq!(name, "Phone 📱");
        assert_eq!(percent, 42);
        assert_eq!(status, ChargeStatus::Charging);
        assert!(parse_card(&json.replace("Connected to your PC", "Disconnected")).is_none());
        assert!(parse_card(&json.replace("Battery 42%", "Battery 142%")).is_none());
    }

    #[test]
    fn rejects_localized_conflicts_and_extra_json() {
        let body =
            r#"{"speak":"Phone - PC に接続しました","body":[{"tooltip":"バッテリー 残量 22%"}]}"#;
        assert_eq!(parse_card(body).unwrap().1, 22);
        let conflict = body.replace("22%\"}", "22%\"},{\"tooltip\":\"バッテリー 残量 23%\"}");
        assert!(parse_card(&conflict).is_none());
        assert!(parse_card(&format!("{body} true")).is_none());
    }
}
