use std::fmt;

/// Jeton CSS selon la spécification CSS Syntax Module Level 3.
#[derive(Debug, Clone, PartialEq)]
pub enum CssToken {
    Ident(String),
    Function(String),
    AtKeyword(String),
    Hash {
        value: String,
        is_id: bool,
    },
    String(String),
    BadString,
    Url(String),
    BadUrl,
    Delim(char),
    Number {
        value: f64,
        is_integer: bool,
    },
    Percentage(f64),
    Dimension {
        value: f64,
        is_integer: bool,
        unit: String,
    },
    Whitespace,
    Cdo,
    Cdc,
    Colon,
    Semicolon,
    Comma,
    LeftBracket,
    RightBracket,
    LeftParen,
    RightParen,
    LeftBrace,
    RightBrace,
    Eof,
}

impl fmt::Display for CssToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CssToken::Ident(s) => write!(f, "{s}"),
            CssToken::Function(s) => write!(f, "{s}("),
            CssToken::AtKeyword(s) => write!(f, "@{s}"),
            CssToken::Hash { value, .. } => write!(f, "#{value}"),
            CssToken::String(s) => write!(f, "\"{s}\""),
            CssToken::BadString => write!(f, "<bad-string>"),
            CssToken::Url(s) => write!(f, "url({s})"),
            CssToken::BadUrl => write!(f, "<bad-url>"),
            CssToken::Delim(c) => write!(f, "{c}"),
            CssToken::Number { value, .. } => write!(f, "{value}"),
            CssToken::Percentage(v) => write!(f, "{v}%"),
            CssToken::Dimension { value, unit, .. } => write!(f, "{value}{unit}"),
            CssToken::Whitespace => write!(f, " "),
            CssToken::Cdo => write!(f, "<!--"),
            CssToken::Cdc => write!(f, "-->"),
            CssToken::Colon => write!(f, ":"),
            CssToken::Semicolon => write!(f, ";"),
            CssToken::Comma => write!(f, ","),
            CssToken::LeftBracket => write!(f, "["),
            CssToken::RightBracket => write!(f, "]"),
            CssToken::LeftParen => write!(f, "("),
            CssToken::RightParen => write!(f, ")"),
            CssToken::LeftBrace => write!(f, "{{"),
            CssToken::RightBrace => write!(f, "}}"),
            CssToken::Eof => Ok(()),
        }
    }
}

/// Tokenizer CSS3 conforme à CSS Syntax Module Level 3 (0 dépendance externe).
pub struct CssTokenizer {
    chars: Vec<char>,
    pos: usize,
}

impl CssTokenizer {
    /// Prépare un flux CSS normalisé (`\r\n`/`\r`/`\f` -> `\n`, `\0` -> `U+FFFD`).
    pub fn new(input: &str) -> Self {
        let mut chars = Vec::with_capacity(input.len());
        let mut iter = input.chars().peekable();
        while let Some(c) = iter.next() {
            match c {
                '\r' => {
                    if iter.peek() == Some(&'\n') {
                        iter.next();
                    }
                    chars.push('\n');
                }
                '\x0C' => chars.push('\n'),
                '\0' => chars.push('\u{FFFD}'),
                _ => chars.push(c),
            }
        }
        Self { chars, pos: 0 }
    }

    /// Tokenize l'intégralité de l'entrée en une liste de `CssToken` (sans `Eof` final).
    pub fn tokenize(input: &str) -> Vec<CssToken> {
        let mut tokenizer = Self::new(input);
        let mut tokens = Vec::new();
        loop {
            let tok = tokenizer.next_token();
            if tok == CssToken::Eof {
                break;
            }
            tokens.push(tok);
        }
        tokens
    }

    #[inline]
    fn peek(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    #[inline]
    fn consume(&mut self) -> Option<char> {
        let c = self.chars.get(self.pos).copied()?;
        self.pos += 1;
        Some(c)
    }

    /// Consomme le prochain jeton CSS3.
    pub fn next_token(&mut self) -> CssToken {
        self.consume_comments();

        let Some(c) = self.consume() else {
            return CssToken::Eof;
        };

        if is_whitespace(c) {
            while let Some(next) = self.peek(0) {
                if is_whitespace(next) {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            return CssToken::Whitespace;
        }

        match c {
            '"' | '\'' => self.consume_string_token(c),
            '#' => {
                let starts_ident = match (self.peek(0), self.peek(1)) {
                    (Some(a), _) if is_ident_char(a) => true,
                    (Some('\\'), Some(b)) if b != '\n' => true,
                    _ => false,
                };
                if starts_ident {
                    let is_id = self.would_start_ident(0);
                    let value = self.consume_ident_sequence();
                    CssToken::Hash { value, is_id }
                } else {
                    CssToken::Delim('#')
                }
            }
            '(' => CssToken::LeftParen,
            ')' => CssToken::RightParen,
            '[' => CssToken::LeftBracket,
            ']' => CssToken::RightBracket,
            '{' => CssToken::LeftBrace,
            '}' => CssToken::RightBrace,
            ',' => CssToken::Comma,
            ':' => CssToken::Colon,
            ';' => CssToken::Semicolon,
            '+' => {
                if self.would_start_number_after_sign() {
                    self.pos -= 1;
                    self.consume_numeric_token()
                } else {
                    CssToken::Delim('+')
                }
            }
            '-' => {
                if self.would_start_number_after_sign() {
                    self.pos -= 1;
                    self.consume_numeric_token()
                } else if self.peek(0) == Some('-') && self.peek(1) == Some('>') {
                    self.pos += 2;
                    CssToken::Cdc
                } else {
                    self.pos -= 1;
                    if self.would_start_ident(0) {
                        self.consume_ident_like_token()
                    } else {
                        self.pos += 1;
                        CssToken::Delim('-')
                    }
                }
            }
            '.' => {
                if self.peek(0).is_some_and(|d| d.is_ascii_digit()) {
                    self.pos -= 1;
                    self.consume_numeric_token()
                } else {
                    CssToken::Delim('.')
                }
            }
            '<' => {
                if self.peek(0) == Some('!')
                    && self.peek(1) == Some('-')
                    && self.peek(2) == Some('-')
                {
                    self.pos += 3;
                    CssToken::Cdo
                } else {
                    CssToken::Delim('<')
                }
            }
            '@' => {
                if self.would_start_ident(0) {
                    let name = self.consume_ident_sequence();
                    CssToken::AtKeyword(name)
                } else {
                    CssToken::Delim('@')
                }
            }
            '\\' => {
                if self.is_valid_escape(self.pos - 1) {
                    self.pos -= 1;
                    self.consume_ident_like_token()
                } else {
                    CssToken::Delim('\\')
                }
            }
            c if c.is_ascii_digit() => {
                self.pos -= 1;
                self.consume_numeric_token()
            }
            c if is_ident_start(c) => {
                self.pos -= 1;
                self.consume_ident_like_token()
            }
            other => CssToken::Delim(other),
        }
    }

    fn consume_comments(&mut self) {
        while self.peek(0) == Some('/') && self.peek(1) == Some('*') {
            self.pos += 2;
            while let Some(c) = self.consume() {
                if c == '*' && self.peek(0) == Some('/') {
                    self.pos += 1;
                    break;
                }
            }
        }
    }

    fn is_valid_escape(&self, slash_pos: usize) -> bool {
        self.chars.get(slash_pos) == Some(&'\\')
            && self.chars.get(slash_pos + 1).is_some_and(|&c| c != '\n')
    }

    fn would_start_ident(&self, offset: usize) -> bool {
        match self.peek(offset) {
            Some('-') => match self.peek(offset + 1) {
                Some(c) if is_ident_start(c) || c == '-' => true,
                Some('\\') => self.is_valid_escape(self.pos + offset + 1),
                _ => false,
            },
            Some('\\') => self.is_valid_escape(self.pos + offset),
            Some(c) => is_ident_start(c),
            None => false,
        }
    }

    fn would_start_number_after_sign(&self) -> bool {
        match self.peek(0) {
            Some(d) if d.is_ascii_digit() => true,
            Some('.') => self.peek(1).is_some_and(|d| d.is_ascii_digit()),
            _ => false,
        }
    }

    fn consume_escaped_code_point(&mut self) -> char {
        let Some(first) = self.consume() else {
            return '\u{FFFD}';
        };
        if first.is_ascii_hexdigit() {
            let mut hex = String::with_capacity(6);
            hex.push(first);
            for _ in 0..5 {
                if let Some(d) = self.peek(0).filter(|c| c.is_ascii_hexdigit()) {
                    self.pos += 1;
                    hex.push(d);
                } else {
                    break;
                }
            }
            if self.peek(0).is_some_and(is_whitespace) {
                self.pos += 1;
            }
            let code = u32::from_str_radix(&hex, 16).unwrap_or(0xFFFD);
            if code == 0 || (0xD800..=0xDFFF).contains(&code) || code > 0x10FFFF {
                '\u{FFFD}'
            } else {
                char::from_u32(code).unwrap_or('\u{FFFD}')
            }
        } else {
            first
        }
    }

    fn consume_ident_sequence(&mut self) -> String {
        let mut out = String::new();
        while let Some(c) = self.peek(0) {
            if is_ident_char(c) {
                self.pos += 1;
                out.push(c);
            } else if c == '\\' && self.is_valid_escape(self.pos) {
                self.pos += 1;
                out.push(self.consume_escaped_code_point());
            } else {
                break;
            }
        }
        out
    }

    fn consume_ident_like_token(&mut self) -> CssToken {
        let name = self.consume_ident_sequence();
        if name.eq_ignore_ascii_case("url") && self.peek(0) == Some('(') {
            self.pos += 1;
            while self.peek(0).is_some_and(is_whitespace) && self.peek(1).is_some_and(is_whitespace)
            {
                self.pos += 1;
            }
            let next = if self.peek(0).is_some_and(is_whitespace) {
                self.peek(1)
            } else {
                self.peek(0)
            };
            if matches!(next, Some('"') | Some('\'')) {
                return CssToken::Function(name);
            }
            return self.consume_url_token();
        }
        if self.peek(0) == Some('(') {
            self.pos += 1;
            CssToken::Function(name)
        } else {
            CssToken::Ident(name)
        }
    }

    fn consume_url_token(&mut self) -> CssToken {
        let mut value = String::new();
        while self.peek(0).is_some_and(is_whitespace) {
            self.pos += 1;
        }
        while let Some(c) = self.consume() {
            match c {
                ')' => return CssToken::Url(value),
                '"' | '\'' | '(' => {
                    self.consume_bad_url_remnants();
                    return CssToken::BadUrl;
                }
                c if is_whitespace(c) => {
                    while self.peek(0).is_some_and(is_whitespace) {
                        self.pos += 1;
                    }
                    return match self.consume() {
                        Some(')') | None => CssToken::Url(value),
                        _ => {
                            self.consume_bad_url_remnants();
                            CssToken::BadUrl
                        }
                    };
                }
                '\\' => {
                    if self.peek(0).is_some_and(|n| n != '\n') {
                        value.push(self.consume_escaped_code_point());
                    } else {
                        self.consume_bad_url_remnants();
                        return CssToken::BadUrl;
                    }
                }
                c if is_non_printable(c) => {
                    self.consume_bad_url_remnants();
                    return CssToken::BadUrl;
                }
                other => value.push(other),
            }
        }
        CssToken::Url(value)
    }

    fn consume_bad_url_remnants(&mut self) {
        while let Some(c) = self.consume() {
            if c == ')' {
                break;
            }
            if c == '\\' && self.peek(0).is_some_and(|n| n != '\n') {
                self.consume_escaped_code_point();
            }
        }
    }

    fn consume_string_token(&mut self, quote: char) -> CssToken {
        let mut value = String::new();
        while let Some(c) = self.consume() {
            if c == quote {
                return CssToken::String(value);
            }
            match c {
                '\n' => {
                    self.pos -= 1;
                    return CssToken::BadString;
                }
                '\\' => match self.peek(0) {
                    None => {}
                    Some('\n') => {
                        self.pos += 1;
                    }
                    Some(_) => {
                        value.push(self.consume_escaped_code_point());
                    }
                },
                other => value.push(other),
            }
        }
        CssToken::String(value)
    }

    fn consume_numeric_token(&mut self) -> CssToken {
        let (value, is_integer) = self.consume_number();
        if self.would_start_ident(0) {
            let unit = self.consume_ident_sequence();
            CssToken::Dimension {
                value,
                is_integer,
                unit,
            }
        } else if self.peek(0) == Some('%') {
            self.pos += 1;
            CssToken::Percentage(value)
        } else {
            CssToken::Number { value, is_integer }
        }
    }

    fn consume_number(&mut self) -> (f64, bool) {
        let mut repr = String::new();
        let mut is_integer = true;

        if matches!(self.peek(0), Some('+') | Some('-')) {
            repr.push(self.consume().unwrap());
        }
        while let Some(d) = self.peek(0).filter(|c| c.is_ascii_digit()) {
            self.pos += 1;
            repr.push(d);
        }
        if self.peek(0) == Some('.') && self.peek(1).is_some_and(|d| d.is_ascii_digit()) {
            is_integer = false;
            repr.push(self.consume().unwrap());
            while let Some(d) = self.peek(0).filter(|c| c.is_ascii_digit()) {
                self.pos += 1;
                repr.push(d);
            }
        }
        if matches!(self.peek(0), Some('e') | Some('E')) {
            let exp_offset = if matches!(self.peek(1), Some('+') | Some('-')) {
                2
            } else {
                1
            };
            if self.peek(exp_offset).is_some_and(|d| d.is_ascii_digit()) {
                is_integer = false;
                repr.push(self.consume().unwrap());
                if matches!(self.peek(0), Some('+') | Some('-')) {
                    repr.push(self.consume().unwrap());
                }
                while let Some(d) = self.peek(0).filter(|c| c.is_ascii_digit()) {
                    self.pos += 1;
                    repr.push(d);
                }
            }
        }

        let value = repr.parse::<f64>().unwrap_or(0.0);
        (value, is_integer)
    }
}

#[inline]
fn is_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n')
}

#[inline]
fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || c >= '\u{0080}'
}

#[inline]
fn is_ident_char(c: char) -> bool {
    is_ident_start(c) || c.is_ascii_digit() || c == '-'
}

#[inline]
fn is_non_printable(c: char) -> bool {
    let code = c as u32;
    code <= 0x08 || code == 0x0B || (0x0E..=0x1F).contains(&code) || code == 0x7F
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenizes_dimensions_colors_and_functions() {
        let tokens = CssTokenizer::tokenize(
            "width: 100px; margin: -1.5rem 50% 2vh; color: #ff00aa; bg: rgba(10, 20, 30, 0.5);",
        );
        assert!(tokens.contains(&CssToken::Dimension {
            value: 100.0,
            is_integer: true,
            unit: "px".into()
        }));
        assert!(tokens.contains(&CssToken::Dimension {
            value: -1.5,
            is_integer: false,
            unit: "rem".into()
        }));
        assert!(tokens.contains(&CssToken::Percentage(50.0)));
        assert!(tokens.contains(&CssToken::Dimension {
            value: 2.0,
            is_integer: true,
            unit: "vh".into()
        }));
        assert!(tokens.contains(&CssToken::Hash {
            value: "ff00aa".into(),
            is_id: true
        }));
        assert!(tokens.contains(&CssToken::Function("rgba".into())));
    }

    #[test]
    fn skips_comments_and_recovers_from_bad_string() {
        let tokens = CssTokenizer::tokenize(
            "/* comment */ body { content: \"broken\n; color: red; /* unclosed",
        );
        assert_eq!(tokens[1], CssToken::Ident("body".into()));
        assert!(tokens.contains(&CssToken::BadString));
        assert!(tokens.contains(&CssToken::Ident("red".into())));
    }

    #[test]
    fn handles_url_and_escapes() {
        let tokens =
            CssTokenizer::tokenize(r#"background: url(https://example.com/a.png); .a\:b {}"#);
        assert!(tokens.contains(&CssToken::Url("https://example.com/a.png".into())));
        assert!(tokens.contains(&CssToken::Ident("a:b".into())));
    }
}
