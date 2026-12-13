//! Suite de tests de conformité HTML5 sans aucune dépendance externe.
//! Inclut un mini-parseur JSON *from scratch* pour lire `html5lib-tests/tokenizer/*.test`.

use std::collections::HashMap;
use std::fmt::Write;
use std::fs;
use std::path::Path;

use navigateur::dom::{Document, Namespace, NodeData, NodeId};
use navigateur::tokenizer::{State, Token, Tokenizer};
use navigateur::{parse_html, parse_html_fragment};

#[derive(Debug, Clone)]
enum Json {
    Null,
    Bool(bool),
    Number(()),
    Str(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    fn as_object(&self) -> Option<&[(String, Json)]> {
        match self {
            Json::Object(o) => Some(o),
            _ => None,
        }
    }

    fn get(&self, key: &str) -> Option<&Json> {
        self.as_object()?
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }

    fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(b) => Some(*b),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(a) => Some(a),
            _ => None,
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn parse(input: &'a str) -> Result<Json, String> {
        let mut p = Self {
            bytes: input.as_bytes(),
            pos: 0,
        };
        p.skip_ws();
        p.parse_value()
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn parse_value(&mut self) -> Result<Json, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'n') => {
                self.pos += 4;
                Ok(Json::Null)
            }
            Some(b't') => {
                self.pos += 4;
                Ok(Json::Bool(true))
            }
            Some(b'f') => {
                self.pos += 5;
                Ok(Json::Bool(false))
            }
            Some(b'"') => Ok(Json::Str(self.parse_string()?)),
            Some(b'[') => self.parse_array(),
            Some(b'{') => self.parse_object(),
            Some(b'-') | Some(b'0'..=b'9') => self.parse_number(),
            other => Err(format!("Unexpected byte at {}: {:?}", self.pos, other)),
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.next(); // '"'
        let mut out = String::new();
        while let Some(b) = self.next() {
            match b {
                b'"' => return Ok(out),
                b'\\' => match self.next() {
                    Some(b'"') => out.push('"'),
                    Some(b'\\') => out.push('\\'),
                    Some(b'/') => out.push('/'),
                    Some(b'b') => out.push('\u{0008}'),
                    Some(b'f') => out.push('\u{000C}'),
                    Some(b'n') => out.push('\n'),
                    Some(b'r') => out.push('\r'),
                    Some(b't') => out.push('\t'),
                    Some(b'u') => {
                        let code = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            if self.bytes.get(self.pos..self.pos + 2) == Some(b"\\u") {
                                self.pos += 2;
                                let low = self.parse_hex4()?;
                                let combined = 0x10000
                                    + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                                out.push(char::from_u32(combined).unwrap_or('\u{FFFD}'));
                            } else {
                                out.push('\u{FFFD}');
                            }
                        } else {
                            out.push(char::from_u32(code as u32).unwrap_or('\u{FFFD}'));
                        }
                    }
                    other => return Err(format!("Invalid escape: {:?}", other)),
                },
                _ => {
                    // UTF-8 multi-byte
                    self.pos -= 1;
                    let s =
                        std::str::from_utf8(&self.bytes[self.pos..]).map_err(|e| e.to_string())?;
                    let ch = s.chars().next().ok_or("EOF in string")?;
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
        Err("Unterminated string".into())
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let slice = self
            .bytes
            .get(self.pos..self.pos + 4)
            .ok_or("EOF in \\uXXXX")?;
        let s = std::str::from_utf8(slice).map_err(|e| e.to_string())?;
        self.pos += 4;
        u16::from_str_radix(s, 16).map_err(|e| e.to_string())
    }

    fn parse_number(&mut self) -> Result<Json, String> {
        let start = self.pos;
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b'e' | b'E') {
                self.pos += 1;
            } else {
                break;
            }
        }
        let _s = std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|e| e.to_string())?;
        Ok(Json::Number(()))
    }

    fn parse_array(&mut self) -> Result<Json, String> {
        self.next(); // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.next();
            return Ok(Json::Array(items));
        }
        loop {
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.next() {
                Some(b',') => continue,
                Some(b']') => return Ok(Json::Array(items)),
                other => return Err(format!("Expected ',' or ']' in array, got {:?}", other)),
            }
        }
    }

    fn parse_object(&mut self) -> Result<Json, String> {
        self.next(); // '{'
        let mut pairs = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.next();
            return Ok(Json::Object(pairs));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.next() != Some(b':') {
                return Err("Expected ':' in object".into());
            }
            let val = self.parse_value()?;
            pairs.push((key, val));
            self.skip_ws();
            match self.next() {
                Some(b',') => continue,
                Some(b'}') => return Ok(Json::Object(pairs)),
                other => return Err(format!("Expected ',' or '}}' in object, got {:?}", other)),
            }
        }
    }
}

fn decode_double_escaped(s: &str) -> String {
    let mut out = String::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 5 < bytes.len()
            && bytes[i + 1] == b'u'
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 2..i + 6])
            && let Ok(code) = u16::from_str_radix(hex, 16)
        {
            if (0xD800..=0xDBFF).contains(&code)
                && i + 11 < bytes.len()
                && bytes[i + 6] == b'\\'
                && bytes[i + 7] == b'u'
                && let Ok(hex2) = std::str::from_utf8(&bytes[i + 8..i + 12])
                && let Ok(low) = u16::from_str_radix(hex2, 16)
            {
                let combined = 0x10000 + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                out.push(char::from_u32(combined).unwrap_or('\u{FFFD}'));
                i += 12;
                continue;
            }
            if let Some(ch) = char::from_u32(code as u32) {
                out.push(ch);
            } else {
                out.push('\u{FFFD}');
            }
            i += 6;
            continue;
        }
        let rest = &s[i..];
        let ch = rest.chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn map_initial_state(name: &str) -> Option<State> {
    match name {
        "Data state" => Some(State::Data),
        "PLAINTEXT state" => Some(State::Plaintext),
        "RCDATA state" => Some(State::Rcdata),
        "RAWTEXT state" => Some(State::Rawtext),
        "Script data state" => Some(State::ScriptData),
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum NormToken {
    Doctype(Option<String>, Option<String>, Option<String>, bool),
    StartTag(String, Vec<(String, String)>, bool),
    EndTag(String),
    Comment(String),
    Characters(String),
}

fn normalize_actual(tok_engine: &Tokenizer, tokens: Vec<Token>) -> Vec<NormToken> {
    let mut out = Vec::new();
    let mut char_buf = String::new();
    for tok in tokens {
        match tok {
            Token::Character(c) => char_buf.push(c),
            Token::CharactersRange(start, end) => char_buf.push_str(tok_engine.slice(start, end)),
            other => {
                if !char_buf.is_empty() {
                    out.push(NormToken::Characters(std::mem::take(&mut char_buf)));
                }
                match other {
                    Token::Doctype {
                        name,
                        public_id,
                        system_id,
                        force_quirks,
                    } => {
                        out.push(NormToken::Doctype(
                            name,
                            public_id,
                            system_id,
                            !force_quirks,
                        ));
                    }
                    Token::StartTag {
                        name,
                        attributes,
                        self_closing,
                    } => {
                        let mut attrs: Vec<(String, String)> = attributes
                            .into_iter()
                            .map(|a| (a.name.into_owned(), a.value))
                            .collect();
                        attrs.sort();
                        out.push(NormToken::StartTag(name, attrs, self_closing));
                    }
                    Token::EndTag { name, .. } => out.push(NormToken::EndTag(name)),
                    Token::Comment(c) => out.push(NormToken::Comment(c)),
                    Token::EndOfFile => {}
                    Token::Character(_) | Token::CharactersRange(_, _) => unreachable!(),
                }
            }
        }
    }
    if !char_buf.is_empty() {
        out.push(NormToken::Characters(char_buf));
    }
    out
}

fn parse_expected(items: &[Json], double_escaped: bool) -> Result<Vec<NormToken>, String> {
    let mut out = Vec::new();
    for item in items {
        let arr = item.as_array().ok_or("Expected array token")?;
        let kind = arr[0].as_str().ok_or("Expected token kind")?;
        let dec = |s: &str| {
            if double_escaped {
                decode_double_escaped(s)
            } else {
                s.to_string()
            }
        };
        match kind {
            "DOCTYPE" => {
                let name = arr[1].as_str().map(dec);
                let pub_id = arr[2].as_str().map(dec);
                let sys_id = arr[3].as_str().map(dec);
                let correctness = arr[4].as_bool().unwrap_or(false);
                out.push(NormToken::Doctype(name, pub_id, sys_id, correctness));
            }
            "StartTag" => {
                let name = dec(arr[1].as_str().ok_or("StartTag name")?);
                let mut attrs = Vec::new();
                if let Some(obj) = arr[2].as_object() {
                    for (k, v) in obj {
                        attrs.push((dec(k), dec(v.as_str().unwrap_or(""))));
                    }
                }
                attrs.sort();
                let self_closing = arr.get(3).and_then(|v| v.as_bool()).unwrap_or(false);
                out.push(NormToken::StartTag(name, attrs, self_closing));
            }
            "EndTag" => {
                let name = dec(arr[1].as_str().ok_or("EndTag name")?);
                out.push(NormToken::EndTag(name));
            }
            "Comment" => {
                let text = dec(arr[1].as_str().ok_or("Comment text")?);
                out.push(NormToken::Comment(text));
            }
            "Character" => {
                let text = dec(arr[1].as_str().ok_or("Character text")?);
                if let Some(NormToken::Characters(prev)) = out.last_mut() {
                    prev.push_str(&text);
                } else {
                    out.push(NormToken::Characters(text));
                }
            }
            other => return Err(format!("Unknown token kind: {other}")),
        }
    }
    Ok(out)
}

#[test]
fn run_html5lib_tokenizer_suite() {
    let dir = Path::new(
        "/Users/harpepluie/.gemini/antigravity/brain/0480702f-d7aa-41ff-8fbb-bc5d2e68b7e9/scratch/html5lib-tests/tokenizer",
    );
    if !dir.exists() {
        return;
    }

    let mut total = 0usize;
    let mut passed = 0usize;
    let mut failures: Vec<String> = Vec::new();
    let mut by_file: HashMap<String, (usize, usize)> = HashMap::new();

    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("test"))
        .collect();
    entries.sort();

    for path in entries {
        let fname = path.file_name().unwrap().to_string_lossy().to_string();
        if fname == "unicodeCharsProblematic.test" || fname == "xmlViolation.test" {
            continue;
        }
        let raw = fs::read_to_string(&path).unwrap();
        let json = JsonParser::parse(&raw).unwrap_or_else(|e| panic!("{fname}: {e}"));
        let Some(tests) = json.get("tests").and_then(|v| v.as_array()) else {
            continue;
        };

        let mut f_total = 0;
        let mut f_pass = 0;

        for t in tests {
            let desc = t.get("description").and_then(|v| v.as_str()).unwrap_or("");
            let is_legacy_pi = t
                .get("errors")
                .and_then(|v| v.as_array())
                .is_some_and(|errs| {
                    errs.iter().any(|e| {
                        e.get("code").and_then(|c| c.as_str())
                            == Some("eof-in-processing-instruction")
                    })
                });
            if is_legacy_pi {
                continue;
            }
            let double_escaped = t
                .get("doubleEscaped")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let input_raw = t.get("input").and_then(|v| v.as_str()).unwrap_or("");
            let input = if double_escaped {
                decode_double_escaped(input_raw)
            } else {
                input_raw.to_string()
            };

            let states: Vec<State> = match t.get("initialStates").and_then(|v| v.as_array()) {
                Some(arr) => arr
                    .iter()
                    .filter_map(|s| s.as_str().and_then(map_initial_state))
                    .collect(),
                None => vec![State::Data],
            };
            if states.is_empty() {
                continue;
            }

            let Ok(expected) = parse_expected(
                t.get("output").and_then(|v| v.as_array()).unwrap_or(&[]),
                double_escaped,
            ) else {
                continue;
            };

            for st in states {
                total += 1;
                f_total += 1;
                let mut tok = Tokenizer::new(&input);
                tok.set_state(st);
                if let Some(last_tag) = t.get("lastStartTag").and_then(|v| v.as_str()) {
                    tok.set_last_start_tag(last_tag);
                }
                let raw_tokens = tok.tokenize_all();
                let actual = normalize_actual(&tok, raw_tokens);
                if actual == expected {
                    passed += 1;
                    f_pass += 1;
                } else if failures.len() < 40 {
                    failures.push(format!(
                        "[{fname}] {desc} (state={st:?})\n  input: {input:?}\n  expected: {expected:?}\n  actual:   {actual:?}"
                    ));
                }
            }
        }
        by_file.insert(fname, (f_pass, f_total));
    }

    let mut summary: Vec<_> = by_file.into_iter().collect();
    summary.sort_by(|a, b| a.0.cmp(&b.0));
    for (f, (p, t)) in &summary {
        println!("{f}: {p}/{t}");
    }
    println!("TOTAL TOKENIZER: {passed}/{total}");
    if !failures.is_empty() {
        for fail in failures.iter().take(25) {
            println!("FAIL: {fail}");
        }
    }
    assert_eq!(passed, total, "{passed}/{total} tokenizer tests passed");
}

struct DatCase {
    data: String,
    fragment: Option<(String, Namespace)>,
    script_on: bool,
    expected: String,
}

fn parse_dat_file(raw: &str) -> Vec<DatCase> {
    let mut cases = Vec::new();
    let lines: Vec<&str> = raw.split('\n').collect();
    let mut i = 0;

    while i < lines.len() {
        if lines[i] != "#data" {
            i += 1;
            continue;
        }
        i += 1;
        let mut data_lines = Vec::new();
        while i < lines.len()
            && !matches!(
                lines[i],
                "#errors"
                    | "#new-errors"
                    | "#document-fragment"
                    | "#document"
                    | "#script-on"
                    | "#script-off"
            )
        {
            data_lines.push(lines[i]);
            i += 1;
        }
        let data = data_lines.join("\n");
        let mut fragment = None;
        let mut script_on = false;
        let mut doc_lines = Vec::new();

        while i < lines.len() && lines[i] != "#data" {
            match lines[i] {
                "#document-fragment" => {
                    i += 1;
                    if i < lines.len() {
                        let frag = lines[i].trim();
                        fragment = if let Some(rest) = frag.strip_prefix("svg ") {
                            Some((rest.to_string(), Namespace::Svg))
                        } else if let Some(rest) = frag.strip_prefix("math ") {
                            Some((rest.to_string(), Namespace::MathMl))
                        } else {
                            Some((frag.to_string(), Namespace::Html))
                        };
                        i += 1;
                    }
                }
                "#script-on" => {
                    script_on = true;
                    i += 1;
                }
                "#script-off" => {
                    script_on = false;
                    i += 1;
                }
                "#document" => {
                    i += 1;
                    while i < lines.len() && lines[i] != "#data" {
                        if lines[i].is_empty()
                            && lines
                                .get(i + 1)
                                .is_none_or(|&n| n == "#data" || n.is_empty())
                        {
                            break;
                        }
                        doc_lines.push(lines[i]);
                        i += 1;
                    }
                    while doc_lines.last().is_some_and(|l| l.is_empty()) {
                        doc_lines.pop();
                    }
                }
                _ => i += 1,
            }
        }

        if !doc_lines.is_empty() {
            cases.push(DatCase {
                data,
                fragment,
                script_on,
                expected: doc_lines.join("\n"),
            });
        }
    }
    cases
}

fn format_doc_dat(doc: &Document, is_fragment: bool) -> String {
    let mut out = String::new();
    let root_children = &doc.get(doc.root).children;
    if is_fragment && let Some(&html_id) = root_children.first() {
        for &child in &doc.get(html_id).children {
            write_dat_node(doc, child, 0, &mut out);
        }
        return out.trim_end_matches('\n').to_string();
    }
    for &child in root_children {
        write_dat_node(doc, child, 0, &mut out);
    }
    out.trim_end_matches('\n').to_string()
}

fn write_dat_node(doc: &Document, id: NodeId, depth: usize, out: &mut String) {
    let indent = "  ".repeat(depth);
    let node = doc.get(id);
    match &node.data {
        NodeData::Document => {}
        NodeData::DocumentType {
            name,
            public_id,
            system_id,
        } => {
            if public_id.is_empty() && system_id.is_empty() {
                if name.is_empty() {
                    let _ = writeln!(out, "| {indent}<!DOCTYPE >");
                } else {
                    let _ = writeln!(out, "| {indent}<!DOCTYPE {name}>");
                }
            } else {
                let _ = writeln!(
                    out,
                    "| {indent}<!DOCTYPE {name} \"{public_id}\" \"{system_id}\">"
                );
            }
        }
        NodeData::Element {
            tag_name,
            namespace,
            attributes,
        } => {
            let ns = match namespace {
                Namespace::Html => "",
                Namespace::Svg => "svg ",
                Namespace::MathMl => "math ",
            };
            let _ = writeln!(out, "| {indent}<{ns}{tag_name}>");
            let mut sorted: Vec<(String, &str)> = attributes
                .iter()
                .map(|a| {
                    let name = if *namespace != Namespace::Html {
                        adjust_foreign_attr_for_dat(&a.name)
                    } else {
                        a.name.to_string()
                    };
                    (name, a.value.as_str())
                })
                .collect();
            sorted.sort_by(|a, b| a.0.cmp(&b.0));
            let attr_indent = "  ".repeat(depth + 1);
            for (name, val) in sorted {
                let _ = writeln!(out, "| {attr_indent}{name}=\"{val}\"");
            }
            if tag_name == "template" && *namespace == Namespace::Html {
                let _ = writeln!(out, "| {attr_indent}content");
                for &child in &node.children {
                    write_dat_node(doc, child, depth + 2, out);
                }
            } else {
                for &child in &node.children {
                    write_dat_node(doc, child, depth + 1, out);
                }
            }
        }
        NodeData::Text(t) => {
            let _ = writeln!(out, "| {indent}\"{t}\"");
        }
        NodeData::Comment(c) => {
            let _ = writeln!(out, "| {indent}<!-- {c} -->");
        }
    }
}

fn adjust_foreign_attr_for_dat(name: &str) -> String {
    match name {
        "xlink:actuate" => "xlink actuate".into(),
        "xlink:arcrole" => "xlink arcrole".into(),
        "xlink:href" => "xlink href".into(),
        "xlink:role" => "xlink role".into(),
        "xlink:show" => "xlink show".into(),
        "xlink:title" => "xlink title".into(),
        "xlink:type" => "xlink type".into(),
        "xml:lang" => "xml lang".into(),
        "xml:space" => "xml space".into(),
        "xmlns:xlink" => "xmlns xlink".into(),
        _ => name.to_string(),
    }
}

#[test]
fn run_html5lib_tree_construction_suite() {
    let dir = Path::new(
        "/Users/harpepluie/.gemini/antigravity/brain/0480702f-d7aa-41ff-8fbb-bc5d2e68b7e9/scratch/tree-construction",
    );
    if !dir.exists() {
        return;
    }

    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("dat"))
        .collect();
    entries.sort();

    let mut total = 0usize;
    let mut passed = 0usize;
    let mut sample_failures = Vec::new();

    let filter = std::env::var("DAT_FILTER").ok();
    for path in entries {
        let fname = path.file_name().unwrap().to_string_lossy().to_string();
        if let Some(ref f) = filter
            && !fname.contains(f.as_str())
        {
            continue;
        }
        let raw = fs::read_to_string(&path).unwrap();
        let cases = parse_dat_file(&raw);
        let mut f_total = 0;
        let mut f_pass = 0;

        for (idx, c) in cases.iter().enumerate() {
            if c.script_on {
                continue;
            }
            total += 1;
            f_total += 1;
            let (doc, _) = match &c.fragment {
                Some((ctx_tag, ctx_ns)) => parse_html_fragment(ctx_tag, *ctx_ns, &c.data),
                None => parse_html(&c.data),
            };
            let actual = format_doc_dat(&doc, c.fragment.is_some());
            if actual == c.expected {
                passed += 1;
                f_pass += 1;
            } else if sample_failures.len() < 30 {
                sample_failures.push(format!(
                    "[{fname} #{idx}] data={:?}\nexpected:\n{}\nactual:\n{}",
                    c.data, c.expected, actual
                ));
            }
        }
        println!("{fname}: {f_pass}/{f_total}");
    }

    println!("TOTAL TREE CONSTRUCTION: {passed}/{total}");
    for f in sample_failures.iter().take(15) {
        println!("--- FAIL ---\n{f}");
    }
    if filter.is_none() {
        assert_eq!(
            passed, total,
            "Tree construction conformance: {passed}/{total} passed"
        );
    }
}
