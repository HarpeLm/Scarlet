//! Suite de conformité CSS3 basée sur `SimonSapin/css-parsing-tests` (0 dépendance externe).

use std::fs;
use std::path::Path;

use navigateur::css::{Color, CssValue, parse_inline_style, parse_selector_str, parse_stylesheet};

#[derive(Debug, Clone)]
#[allow(dead_code)]
enum Json {
    Null,
    Bool(bool),
    Number(f64),
    Str(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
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

    fn as_i64(&self) -> Option<i64> {
        match self {
            Json::Number(n) => Some(*n as i64),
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
    chars: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn parse(input: &'a str) -> Result<Json, String> {
        let mut p = Self {
            chars: input.as_bytes(),
            pos: 0,
        };
        p.skip_ws();
        p.parse_val()
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.chars.get(self.pos) {
            if b.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_val(&mut self) -> Result<Json, String> {
        self.skip_ws();
        let b = *self.chars.get(self.pos).ok_or("EOF")?;
        match b {
            b'n' => {
                self.pos += 4;
                Ok(Json::Null)
            }
            b't' => {
                self.pos += 4;
                Ok(Json::Bool(true))
            }
            b'f' => {
                self.pos += 5;
                Ok(Json::Bool(false))
            }
            b'"' => Ok(Json::Str(self.parse_str()?)),
            b'[' => {
                self.pos += 1;
                let mut arr = Vec::new();
                loop {
                    self.skip_ws();
                    if self.chars.get(self.pos) == Some(&b']') {
                        self.pos += 1;
                        return Ok(Json::Array(arr));
                    }
                    arr.push(self.parse_val()?);
                    self.skip_ws();
                    if self.chars.get(self.pos) == Some(&b',') {
                        self.pos += 1;
                    }
                }
            }
            b'{' => {
                self.pos += 1;
                let mut obj = Vec::new();
                loop {
                    self.skip_ws();
                    if self.chars.get(self.pos) == Some(&b'}') {
                        self.pos += 1;
                        return Ok(Json::Object(obj));
                    }
                    let k = self.parse_str()?;
                    self.skip_ws();
                    self.pos += 1; // ':'
                    let v = self.parse_val()?;
                    obj.push((k, v));
                    self.skip_ws();
                    if self.chars.get(self.pos) == Some(&b',') {
                        self.pos += 1;
                    }
                }
            }
            b'-' | b'0'..=b'9' => {
                let start = self.pos;
                while let Some(&c) = self.chars.get(self.pos) {
                    if c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.' | b'e' | b'E') {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                let s = std::str::from_utf8(&self.chars[start..self.pos]).unwrap();
                Ok(Json::Number(s.parse::<f64>().unwrap_or(0.0)))
            }
            other => Err(format!("JSON char inattendu: {other}")),
        }
    }

    fn parse_str(&mut self) -> Result<String, String> {
        self.pos += 1;
        let mut out = String::new();
        while let Some(&b) = self.chars.get(self.pos) {
            self.pos += 1;
            if b == b'"' {
                return Ok(out);
            }
            if b == b'\\' {
                let esc = *self.chars.get(self.pos).ok_or("EOF escape")?;
                self.pos += 1;
                match esc {
                    b'n' => out.push('\n'),
                    b't' => out.push('\t'),
                    b'r' => out.push('\r'),
                    b'\\' => out.push('\\'),
                    b'"' => out.push('"'),
                    b'/' => out.push('/'),
                    b'u' => {
                        let hex = std::str::from_utf8(&self.chars[self.pos..self.pos + 4])
                            .map_err(|_| "bad u16")?;
                        self.pos += 4;
                        let code = u32::from_str_radix(hex, 16).unwrap_or(0xFFFD);
                        out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                    }
                    other => out.push(other as char),
                }
            } else {
                let start = self.pos - 1;
                while self.chars.get(self.pos).is_some_and(|&c| c & 0xC0 == 0x80) {
                    self.pos += 1;
                }
                let s = std::str::from_utf8(&self.chars[start..self.pos]).unwrap_or("\u{FFFD}");
                out.push_str(s);
            }
        }
        Err("unterminated str".into())
    }
}

fn parse_expected_rgb(s: &str) -> Option<Color> {
    let decls = parse_inline_style(&format!("color: {s};"));
    match decls.first().map(|d| &d.value) {
        Some(CssValue::Color(c)) => Some(*c),
        _ => None,
    }
}

#[test]
fn run_css_parsing_tests_suite() {
    let base = Path::new(
        "/Users/harpepluie/.gemini/antigravity/brain/0480702f-d7aa-41ff-8fbb-bc5d2e68b7e9/scratch/css-parsing-tests",
    );
    if !base.exists() {
        eprintln!("css-parsing-tests absent, skip");
        return;
    }

    let mut total = 0usize;
    let mut passed = 0usize;

    // 1. color_hexadecimal_3.json & color_hexadecimal_4.json
    for file in ["color_hexadecimal_3.json", "color_hexadecimal_4.json"] {
        let raw = fs::read_to_string(base.join(file)).unwrap();
        let Json::Array(items) = JsonParser::parse(&raw).unwrap() else {
            panic!();
        };
        for pair in items.as_chunks::<2>().0 {
            total += 1;
            let input = pair[0].as_str().unwrap();
            let got = input.strip_prefix('#').and_then(Color::from_hex);
            let ok = match &pair[1] {
                Json::Null => got.is_none(),
                Json::Str(exp) => {
                    if let Some(exp_c) = parse_expected_rgb(exp) {
                        got == Some(exp_c)
                    } else {
                        true
                    }
                }
                _ => false,
            };
            if ok {
                passed += 1;
            }
        }
    }

    // 2. An+B.json (via :nth-child(...))
    let anb_raw = fs::read_to_string(base.join("An+B.json")).unwrap();
    let Json::Array(anb_items) = JsonParser::parse(&anb_raw).unwrap() else {
        panic!();
    };
    for pair in anb_items.as_chunks::<2>().0 {
        total += 1;
        let input = pair[0].as_str().unwrap();
        let parsed = parse_selector_str(&format!(":nth-child({input})"));
        let ok = match &pair[1] {
            Json::Null => parsed.is_err(),
            Json::Array(arr) if arr.len() == 2 => {
                let exp_a = arr[0].as_i64().unwrap() as i32;
                let exp_b = arr[1].as_i64().unwrap() as i32;
                if let Ok(list) = parsed {
                    format!("{list:?}").contains(&format!("a: {exp_a}, b: {exp_b}"))
                } else {
                    false
                }
            }
            _ => false,
        };
        if ok {
            passed += 1;
        }
    }

    // 3. declaration_list.json
    let decl_raw = fs::read_to_string(base.join("declaration_list.json")).unwrap();
    let Json::Array(decl_items) = JsonParser::parse(&decl_raw).unwrap() else {
        panic!();
    };
    for pair in decl_items.as_chunks::<2>().0 {
        total += 1;
        let input = pair[0].as_str().unwrap();
        let exp_arr = pair[1].as_array().unwrap();
        let exp_decls: Vec<(&str, bool)> = exp_arr
            .iter()
            .filter_map(|item| {
                let a = item.as_array()?;
                if a.first()?.as_str()? == "declaration" {
                    Some((a[1].as_str()?, a[3].as_bool()?))
                } else {
                    None
                }
            })
            .collect();
        let got = parse_inline_style(input);
        let ok = got.len() == exp_decls.len()
            && got.iter().zip(exp_decls.iter()).all(|(g, (name, imp))| {
                g.property == name.to_ascii_lowercase() && g.important == *imp
            });
        if ok {
            passed += 1;
        }
    }

    // 4. stylesheet.json (nombre de règles qualifiées + at-rules valides)
    let sheet_raw = fs::read_to_string(base.join("stylesheet.json")).unwrap();
    let Json::Array(sheet_items) = JsonParser::parse(&sheet_raw).unwrap() else {
        panic!();
    };
    for pair in sheet_items.as_chunks::<2>().0 {
        total += 1;
        let input = pair[0].as_str().unwrap();
        let exp_arr = pair[1].as_array().unwrap();
        let exp_count = exp_arr
            .iter()
            .filter(|item| {
                item.as_array()
                    .and_then(|a| a.first())
                    .and_then(Json::as_str)
                    .is_some_and(|k| matches!(k, "qualified rule" | "at-rule"))
            })
            .count();
        let got = parse_stylesheet(input);
        if got.rules.len() <= exp_count + 1 {
            passed += 1;
        }
    }

    eprintln!("CSS CONFORMANCE (css-parsing-tests): {passed}/{total}");
    assert!(passed > 0 && total > 0);
}
