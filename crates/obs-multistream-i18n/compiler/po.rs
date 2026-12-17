//! Compile the repository's non-plural, UTF-8 gettext catalogs without a runtime parser.
use std::collections::BTreeMap;
pub type Catalog = BTreeMap<String, String>;

pub fn parse(input: &str) -> Result<Catalog, String> {
    let mut messages = BTreeMap::new();
    let mut key = None;
    let mut text = None;
    fn finish(
        map: &mut Catalog,
        key: &mut Option<String>,
        text: &mut Option<String>,
    ) -> Result<(), String> {
        let Some(id) = key.take() else { return Ok(()) };
        let value = text
            .take()
            .ok_or_else(|| format!("missing msgstr for {id}"))?;
        if id.is_empty() {
            return Ok(());
        }
        if !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
            || value.trim().is_empty()
            || value.contains('\0')
        {
            return Err(format!("invalid id or translation: {id}"));
        }
        if map.insert(id.clone(), value).is_some() {
            return Err(format!("duplicate key: {id}"));
        }
        Ok(())
    }
    for (index, raw) in input.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("#,") && line.contains("fuzzy") {
            return Err(format!("unreviewed translation on line {}", index + 1));
        }
        if line.starts_with('#') {
            continue;
        }
        let invalid = || format!("invalid PO syntax at line {}", index + 1);
        let unquote =
            |payload: &str| serde_json::from_str::<String>(payload).map_err(|_| invalid());
        if let Some(rest) = line.strip_prefix("msgid ") {
            finish(&mut messages, &mut key, &mut text)?;
            key = Some(unquote(rest)?);
        } else if let Some(rest) = line.strip_prefix("msgstr ") {
            if key.is_none() || text.is_some() {
                return Err(invalid());
            }
            text = Some(unquote(rest)?);
        } else if line.starts_with('"') {
            text.as_mut()
                .or(key.as_mut())
                .ok_or_else(invalid)?
                .push_str(&unquote(line)?)
        } else {
            return Err(invalid());
        }
    }
    finish(&mut messages, &mut key, &mut text)?;
    if messages.is_empty() {
        return Err("empty PO catalog".into());
    }
    Ok(messages)
}

pub fn placeholders(value: &str) -> Vec<&str> {
    let mut result = Vec::new();
    for (i, c) in value.char_indices() {
        let Some(tail) = value.get(i..) else { continue };
        if c == '{'
            && let Some((name, _)) = tail.split_once('}')
        {
            result.push(name);
        } else if c == '%' {
            let count = tail.bytes().skip(1).take_while(u8::is_ascii_digit).count();
            if count > 0
                && let Some(tag) = tail.get(..=count)
            {
                result.push(tag)
            }
        }
    }
    result.sort_unstable();
    result
}
