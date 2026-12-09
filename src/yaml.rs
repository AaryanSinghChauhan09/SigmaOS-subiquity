//! Minimal YAML-subset parser for autoinstall/curtin documents.
//!
//! Supports the constructs used by Debian autoinstall and curtin storage
//! configs: block mappings, block sequences (including sequences nested
//! under a key at the same indent, and curtin's `- - row` style),
//! `- ` items (scalar, inline map start, or nested sequence), flow
//! `[a, b]` / `{k: v}` collections, single/double-quoted scalars,
//! `#` comments, and `|`/`>` block scalars. Anything outside the subset
//! is an error — fail-fast rather than guessing.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt;

/// A parsed YAML value.
#[derive(Debug, Clone, PartialEq)]
pub enum Yaml {
    /// Scalar string (quotes already stripped, block scalars joined).
    Scalar(String),
    /// Block/flow sequence.
    Seq(Vec<Yaml>),
    /// Block/flow mapping.
    Map(BTreeMap<String, Yaml>),
    /// `null` / `~` / empty value.
    Null,
}

impl Yaml {
    /// Borrow as map, if this value is one.
    pub fn as_map(&self) -> Option<&BTreeMap<String, Yaml>> {
        match self {
            Yaml::Map(m) => Some(m),
            _ => None,
        }
    }
    /// Borrow as sequence, if this value is one.
    pub fn as_seq(&self) -> Option<&Vec<Yaml>> {
        match self {
            Yaml::Seq(s) => Some(s),
            _ => None,
        }
    }
    /// Scalar text, if this value is one.
    pub fn as_scalar(&self) -> Option<&str> {
        match self {
            Yaml::Scalar(s) => Some(s),
            _ => None,
        }
    }
    /// Scalar text or empty string for non-scalars.
    pub fn scalar_or_empty(&self) -> &str {
        match self {
            Yaml::Scalar(s) => s,
            _ => "",
        }
    }
    /// Look up a key in a map value.
    pub fn get(&self, key: &str) -> Option<&Yaml> {
        self.as_map().and_then(|m| m.get(key))
    }
    /// Parse a scalar as bool (true/false/yes/no/on/off, case-insensitive).
    pub fn as_bool(&self) -> Option<bool> {
        match self.as_scalar()?.to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => Some(true),
            "false" | "no" | "off" | "0" => Some(false),
            _ => None,
        }
    }
    /// Parse a scalar as i64.
    pub fn as_i64(&self) -> Option<i64> {
        self.as_scalar()?.trim().parse().ok()
    }
    /// Iterate sequence items.
    pub fn iter_seq(&self) -> impl Iterator<Item = &Yaml> {
        self.as_seq().into_iter().flatten()
    }
}

/// Parse errors carry line numbers for diagnostics.
#[derive(Debug)]
pub struct YamlError {
    /// 1-based line number where parsing failed.
    pub line: usize,
    /// Human-readable reason.
    pub message: String,
}

impl fmt::Display for YamlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}
impl std::error::Error for YamlError {}

type PResult<T> = Result<T, YamlError>;

fn err<T>(line: usize, msg: impl Into<String>) -> PResult<T> {
    Err(YamlError {
        line,
        message: msg.into(),
    })
}

#[derive(Debug)]
struct Line {
    num: usize,
    indent: usize,
    text: String,
}

fn is_seq_item(text: &str) -> bool {
    text == "-" || text.starts_with("- ")
}

/// Strip a trailing `#` comment that is not inside quotes.
fn strip_comment(s: &str) -> &str {
    let mut in_s = false;
    let mut in_d = false;
    let mut prev_bs = false;
    for (i, c) in s.char_indices() {
        match c {
            '\\' if in_d && !prev_bs => prev_bs = true,
            '\'' if !in_d => in_s = !in_s,
            '"' if !in_s => in_d = !in_d,
            '#' if !in_s && !in_d => {
                if i == 0 || s[..i].ends_with(char::is_whitespace) {
                    return s[..i].trim_end();
                }
            }
            _ => prev_bs = false,
        }
    }
    s.trim_end()
}

fn logical_lines(src: &str) -> PResult<Vec<Line>> {
    let mut out = Vec::new();
    for (idx, raw) in src.lines().enumerate() {
        let num = idx + 1;
        let no_comment = strip_comment(raw);
        if no_comment.trim().is_empty() {
            continue;
        }
        let indent = no_comment.len() - no_comment.trim_start().len();
        if no_comment[..indent].contains('\t') {
            return err(num, "tab indentation is not allowed");
        }
        out.push(Line {
            num,
            indent,
            text: no_comment.trim_start().to_string(),
        });
    }
    Ok(out)
}

/// Parse a YAML-subset document into a [`Yaml`] value.
pub fn parse(src: &str) -> PResult<Yaml> {
    let lines = logical_lines(src)?;
    if lines.is_empty() {
        return Ok(Yaml::Map(BTreeMap::new()));
    }
    let mut pos = 0usize;
    let v = parse_block(&lines, &mut pos, lines[0].indent)?;
    if pos != lines.len() {
        return err(lines[pos].num, "unexpected trailing content");
    }
    Ok(v)
}

/// Parse the block starting at `pos`. `base` is the indent of its first
/// line; a block may be a map or a seq.
fn parse_block(lines: &[Line], pos: &mut usize, base: usize) -> PResult<Yaml> {
    if *pos >= lines.len() || lines[*pos].indent < base {
        return Ok(Yaml::Null);
    }
    if lines[*pos].indent > base {
        return err(lines[*pos].num, "inconsistent indentation");
    }
    if is_seq_item(&lines[*pos].text) {
        parse_seq(lines, pos, base)
    } else {
        parse_map(lines, pos, base)
    }
}

/// Parse `key: value` mapping lines at `base` indent.
fn parse_map(lines: &[Line], pos: &mut usize, base: usize) -> PResult<Yaml> {
    let mut map = BTreeMap::new();
    while *pos < lines.len() {
        let l = &lines[*pos];
        if l.indent != base || is_seq_item(&l.text) {
            break;
        }
        let (key, rest) = split_key(&l.text).ok_or_else(|| YamlError {
            line: l.num,
            message: format!("expected 'key: value', got {:?}", l.text),
        })?;
        *pos += 1;
        let val = parse_value_after_key(lines, pos, base, rest, l.num)?;
        if map.insert(key, val).is_some() {
            return err(l.num, "duplicate mapping key");
        }
    }
    Ok(Yaml::Map(map))
}

/// Resolve the value for a `key: rest` pair: inline scalar/flow, block
/// scalar, or a nested block (deeper indent, or same-indent sequence —
/// legal YAML for block sequences under a mapping key).
fn parse_value_after_key(
    lines: &[Line],
    pos: &mut usize,
    base: usize,
    rest: &str,
    line: usize,
) -> PResult<Yaml> {
    if rest.is_empty() {
        if *pos < lines.len() {
            let n = &lines[*pos];
            if n.indent > base {
                return parse_block(lines, pos, n.indent);
            }
            if n.indent == base && is_seq_item(&n.text) {
                return parse_seq(lines, pos, base);
            }
        }
        return Ok(Yaml::Null);
    }
    if matches!(rest, "|" | ">" | "|-" | ">-" | "|+" | ">+") {
        return parse_block_scalar(lines, pos, base, rest.starts_with('>'));
    }
    parse_flow_or_scalar(rest, line)
}

/// Parse `- item` sequence lines at `base` indent.
fn parse_seq(lines: &[Line], pos: &mut usize, base: usize) -> PResult<Yaml> {
    let mut seq = Vec::new();
    while *pos < lines.len() {
        let l = &lines[*pos];
        if l.indent != base || !is_seq_item(&l.text) {
            break;
        }
        let item_text = if l.text == "-" {
            ""
        } else {
            l.text[2..].trim_start()
        };
        let item_line = l.num;
        *pos += 1;

        if item_text.is_empty() {
            if *pos < lines.len() && lines[*pos].indent > base {
                seq.push(parse_block(lines, pos, lines[*pos].indent)?);
            } else {
                seq.push(Yaml::Null);
            }
            continue;
        }

        // Curtin style: `- - elem` opens a nested sequence row. Sibling
        // elements appear as `- elem` at indent base+2; deeper lines are
        // continuations of the previous element (block-map row attrs).
        if item_text == "-" || item_text.starts_with("- ") {
            seq.push(parse_curtin_row(lines, pos, base, item_text, item_line)?);
            continue;
        }

        // `- key: value` starts a map item; following `key:` lines at a
        // deeper indent continue that map.
        if let Some((key, rest)) = split_key(item_text) {
            let mut item_map = BTreeMap::new();
            let first_val = if rest.is_empty() {
                // Value may be a nested block on following deeper lines.
                if *pos < lines.len() && lines[*pos].indent > base {
                    parse_block(lines, pos, lines[*pos].indent)?
                } else {
                    Yaml::Null
                }
            } else {
                parse_flow_or_scalar(rest, item_line)?
            };
            item_map.insert(key, first_val);
            // Continuation keys: deeper indent, not seq items.
            if *pos < lines.len() && lines[*pos].indent > base && !is_seq_item(&lines[*pos].text) {
                let cont = parse_map(lines, pos, lines[*pos].indent)?;
                if let Yaml::Map(extra) = cont {
                    for (k, v) in extra {
                        item_map.insert(k, v);
                    }
                }
            }
            seq.push(Yaml::Map(item_map));
            continue;
        }

        // Plain scalar / flow item.
        seq.push(parse_flow_or_scalar(item_text, item_line)?);
    }
    Ok(Yaml::Seq(seq))
}

/// Parse a curtin-style row opened by `- - first`. The first element's
/// body is `first_body` (text after the inner `- `). Collects sibling
/// `- elem` lines at `base + 2` and deeper continuation lines (block-map
/// attributes for the last element).
fn parse_curtin_row(
    lines: &[Line],
    pos: &mut usize,
    base: usize,
    first_body: &str,
    line: usize,
) -> PResult<Yaml> {
    // first_body starts with "- " or is "-"; strip the inner dash.
    let first_elem = if first_body == "-" {
        ""
    } else {
        first_body[2..].trim_start()
    };
    let mut elems: Vec<(usize, String)> = vec![(line, first_elem.to_string())];
    // Collect everything deeper than `base` that belongs to this row.
    let mut tail: Vec<&Line> = Vec::new();
    while *pos < lines.len() && lines[*pos].indent > base {
        let l = &lines[*pos];
        if l.indent == base + 2 && is_seq_item(&l.text) {
            let body = if l.text == "-" {
                ""
            } else {
                l.text[2..].trim_start()
            };
            elems.push((l.num, body.to_string()));
        } else {
            tail.push(l);
        }
        *pos += 1;
    }
    // `tail` holds deeper-indented continuation lines (e.g. block-map
    // attributes of the last element). They must be parsed as a map and
    // merged into the last element when it is map-like.
    let mut tail_map = BTreeMap::new();
    if !tail.is_empty() {
        let indent = tail[0].indent;
        // Build a synthetic slice view: parse_map needs &[Line]; tail is
        // a Vec<&Line> — clone into owned Lines.
        let owned: Vec<Line> = tail
            .iter()
            .map(|l| Line {
                num: l.num,
                indent: l.indent,
                text: l.text.clone(),
            })
            .collect();
        let mut tpos = 0usize;
        match parse_map(&owned, &mut tpos, indent)? {
            Yaml::Map(m) => tail_map = m,
            other => {
                return err(
                    tail[0].num,
                    format!("expected mapping continuation in curtin row, got {other:?}"),
                )
            }
        }
    }

    // Convert element bodies to Yaml values. An element body containing
    // `key:` starts a map; merge tail_map into the LAST element only
    // (curtin row attrs are always the final dict).
    let n = elems.len();
    let mut row = Vec::with_capacity(n);
    for (i, (num, body)) in elems.iter().enumerate() {
        let v = if let Some((k, rest)) = split_key(body) {
            let mut m = BTreeMap::new();
            let first = if rest.is_empty() {
                Yaml::Null
            } else {
                parse_flow_or_scalar(rest, *num)?
            };
            if first != Yaml::Null || !rest.is_empty() {
                m.insert(k, first);
            }
            if i == n - 1 {
                for (k2, v2) in tail_map.iter() {
                    m.insert(k2.clone(), v2.clone());
                }
            }
            Yaml::Map(m)
        } else {
            let mut v = parse_flow_or_scalar(body, *num)?;
            if i == n - 1 && !tail_map.is_empty() {
                // Scalar last element cannot take attrs — attach anyway
                // is wrong; treat as error.
                return err(
                    *num,
                    "curtin row has attribute block after a scalar element",
                );
            }
            let _ = &mut v;
            v
        };
        row.push(v);
    }
    Ok(Yaml::Seq(row))
}

/// Split `key: rest` at the first colon followed by space/EOL.
fn split_key(text: &str) -> Option<(String, &str)> {
    if text.starts_with('"')
        || text.starts_with('\'')
        || text.starts_with('-')
        || text.starts_with('{')
        || text.starts_with('[')
    {
        return None;
    }
    for (i, c) in text.char_indices() {
        if c == ':' && (i + 1 == text.len() || text[i + 1..].starts_with(char::is_whitespace)) {
            let key = text[..i].trim();
            if key.is_empty() {
                return None;
            }
            return Some((key.to_string(), text[i + 1..].trim_start()));
        }
    }
    None
}

/// Parse a scalar or inline flow collection.
fn parse_flow_or_scalar(text: &str, line: usize) -> PResult<Yaml> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(Yaml::Null);
    }
    match t.chars().next().unwrap() {
        '[' | '{' => {
            let (v, rest) = parse_flow(t, 0).map_err(|e| YamlError {
                line,
                message: e.message,
            })?;
            if !rest.trim().is_empty() {
                return err(
                    line,
                    format!("trailing content after flow collection: {rest:?}"),
                );
            }
            Ok(v)
        }
        '"' => parse_quoted(t, '"', line).map(|(v, _)| Yaml::Scalar(v)),
        '\'' => parse_quoted(t, '\'', line).map(|(v, _)| Yaml::Scalar(v)),
        _ => {
            if matches!(t, "null" | "~" | "Null" | "NULL") {
                Ok(Yaml::Null)
            } else {
                Ok(Yaml::Scalar(t.to_string()))
            }
        }
    }
}

/// Parse a quoted scalar starting at `s[0]`; returns (value, rest).
fn parse_quoted(s: &str, quote: char, line: usize) -> PResult<(String, &str)> {
    let bytes = s.as_bytes();
    let mut out = String::new();
    let mut i = 1;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c == '\\' && quote == '"' && i + 1 < bytes.len() {
            let n = bytes[i + 1] as char;
            out.push(match n {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                '"' => '"',
                '\\' => '\\',
                other => other,
            });
            i += 2;
            continue;
        }
        if c == quote {
            if quote == '\'' && i + 1 < bytes.len() && bytes[i + 1] as char == '\'' {
                out.push('\'');
                i += 2;
                continue;
            }
            return Ok((out, &s[i + 1..]));
        }
        out.push(c);
        i += 1;
    }
    err(line, "unterminated quoted scalar")
}

/// Parse flow `[ ... ]` or `{ ... }` starting at position `pos`.
fn parse_flow(s: &str, pos: usize) -> PResult<(Yaml, &str)> {
    let bytes = s.as_bytes();
    let open = bytes[pos] as char;
    let close = if open == '[' { ']' } else { '}' };
    let mut i = pos + 1;
    let mut items: Vec<(Option<String>, Yaml)> = Vec::new();
    let mut depth = 0i32;
    let mut in_s = false;
    let mut in_d = false;
    let mut item_start = i;

    macro_rules! flush_item {
        () => {{
            let raw = s[item_start..i].trim();
            if !raw.is_empty() {
                if open == '{' {
                    let Some((k, r)) = split_key(raw) else {
                        return err(
                            0,
                            format!("expected 'key: value' in flow mapping, got {raw:?}"),
                        );
                    };
                    let v = if r.is_empty() {
                        Yaml::Null
                    } else {
                        parse_flow_or_scalar(r, 0)?
                    };
                    items.push((Some(k), v));
                } else {
                    items.push((None, parse_flow_or_scalar(raw, 0)?));
                }
            }
        }};
    }

    while i < bytes.len() {
        let c = bytes[i] as char;
        if in_s {
            if c == '\'' {
                in_s = false;
            }
            i += 1;
            continue;
        }
        if in_d {
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == '"' {
                in_d = false;
            }
            i += 1;
            continue;
        }
        match c {
            '\'' => in_s = true,
            '"' => in_d = true,
            '[' | '{' => {
                depth += 1;
                i += 1;
            }
            ']' | '}' => {
                if depth == 0 && c == close {
                    flush_item!();
                    let rest = &s[i + 1..];
                    return if open == '[' {
                        Ok((Yaml::Seq(items.into_iter().map(|(_, v)| v).collect()), rest))
                    } else {
                        let mut m = BTreeMap::new();
                        for (k, v) in items {
                            m.insert(k.expect("flow map items have keys"), v);
                        }
                        Ok((Yaml::Map(m), rest))
                    };
                }
                depth -= 1;
                i += 1;
            }
            ',' if depth == 0 => {
                flush_item!();
                i += 1;
                item_start = i;
            }
            _ => i += 1,
        }
    }
    err(0, "unterminated flow collection")
}

/// Parse `|` or `>` block scalar content at deeper indent.
fn parse_block_scalar(lines: &[Line], pos: &mut usize, base: usize, folded: bool) -> PResult<Yaml> {
    let mut parts: Vec<&str> = Vec::new();
    let mut j = *pos;
    while j < lines.len() && lines[j].indent > base {
        parts.push(lines[j].text.as_str());
        j += 1;
    }
    *pos = j;
    if parts.is_empty() {
        return Ok(Yaml::Scalar(String::new()));
    }
    // `text` was left-trimmed at the block's base indent; literal blocks
    // keep relative indentation only approximately. Autoinstall rarely
    // uses block scalars — join conservatively.
    let body = if folded {
        parts.join(" ")
    } else {
        parts.join("\n")
    };
    Ok(Yaml::Scalar(body))
}
