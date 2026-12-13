/// Jeton ECMAScript produit par le lexer JS.
#[derive(Debug, Clone, PartialEq)]
pub enum JsToken {
    // Littéraux & identifiants
    Number(f64),
    String(String),
    Ident(String),
    True,
    False,
    Null,
    Undefined,

    // Mots-clés
    Let,
    Const,
    Var,
    Function,
    Return,
    If,
    Else,
    While,
    For,
    Of,
    Break,
    Continue,
    Try,
    Catch,
    Throw,
    Typeof,
    New,
    Instanceof,
    In,

    // Ponctuation
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Semicolon,
    Comma,
    Dot,
    DotDotDot,
    Colon,
    Question,
    Arrow, // =>

    // Opérateurs
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    PlusPlus,
    MinusMinus,
    Eq,
    EqEq,
    EqEqEq,
    Bang,
    BangEq,
    BangEqEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    AndAnd,
    OrOr,
    Nullish, // ??
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,

    Eof,
}

/// Lexer ECMAScript 100 % from scratch.
pub struct JsLexer {
    chars: Vec<char>,
    pos: usize,
}

impl JsLexer {
    pub fn new(input: &str) -> Self {
        Self {
            chars: input.chars().collect(),
            pos: 0,
        }
    }

    pub fn tokenize(input: &str) -> Result<Vec<JsToken>, String> {
        let mut lexer = Self::new(input);
        let mut tokens = Vec::new();
        loop {
            let tok = lexer.next_token()?;
            let is_eof = tok == JsToken::Eof;
            tokens.push(tok);
            if is_eof {
                break;
            }
        }
        Ok(tokens)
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

    fn skip_whitespace_and_comments(&mut self) {
        loop {
            while self.peek(0).is_some_and(char::is_whitespace) {
                self.pos += 1;
            }
            if self.peek(0) == Some('/') && self.peek(1) == Some('/') {
                self.pos += 2;
                while let Some(c) = self.consume() {
                    if c == '\n' {
                        break;
                    }
                }
                continue;
            }
            if self.peek(0) == Some('/') && self.peek(1) == Some('*') {
                self.pos += 2;
                while let Some(c) = self.consume() {
                    if c == '*' && self.peek(0) == Some('/') {
                        self.pos += 1;
                        break;
                    }
                }
                continue;
            }
            break;
        }
    }

    pub fn next_token(&mut self) -> Result<JsToken, String> {
        self.skip_whitespace_and_comments();
        let Some(c) = self.consume() else {
            return Ok(JsToken::Eof);
        };

        let tok = match c {
            '(' => JsToken::LParen,
            ')' => JsToken::RParen,
            '{' => JsToken::LBrace,
            '}' => JsToken::RBrace,
            '[' => JsToken::LBracket,
            ']' => JsToken::RBracket,
            ';' => JsToken::Semicolon,
            ',' => JsToken::Comma,
            '.' => {
                if self.peek(0) == Some('.') && self.peek(1) == Some('.') {
                    self.pos += 2;
                    JsToken::DotDotDot
                } else {
                    JsToken::Dot
                }
            }
            ':' => JsToken::Colon,
            '?' => {
                if self.peek(0) == Some('?') {
                    self.pos += 1;
                    JsToken::Nullish
                } else {
                    JsToken::Question
                }
            }
            '+' => {
                if self.peek(0) == Some('+') {
                    self.pos += 1;
                    JsToken::PlusPlus
                } else if self.peek(0) == Some('=') {
                    self.pos += 1;
                    JsToken::PlusEq
                } else {
                    JsToken::Plus
                }
            }
            '-' => {
                if self.peek(0) == Some('-') {
                    self.pos += 1;
                    JsToken::MinusMinus
                } else if self.peek(0) == Some('=') {
                    self.pos += 1;
                    JsToken::MinusEq
                } else {
                    JsToken::Minus
                }
            }
            '*' => {
                if self.peek(0) == Some('=') {
                    self.pos += 1;
                    JsToken::StarEq
                } else {
                    JsToken::Star
                }
            }
            '/' => {
                if self.peek(0) == Some('=') {
                    self.pos += 1;
                    JsToken::SlashEq
                } else {
                    JsToken::Slash
                }
            }
            '%' => JsToken::Percent,
            '=' => {
                if self.peek(0) == Some('=') {
                    self.pos += 1;
                    if self.peek(0) == Some('=') {
                        self.pos += 1;
                        JsToken::EqEqEq
                    } else {
                        JsToken::EqEq
                    }
                } else if self.peek(0) == Some('>') {
                    self.pos += 1;
                    JsToken::Arrow
                } else {
                    JsToken::Eq
                }
            }
            '!' => {
                if self.peek(0) == Some('=') {
                    self.pos += 1;
                    if self.peek(0) == Some('=') {
                        self.pos += 1;
                        JsToken::BangEqEq
                    } else {
                        JsToken::BangEq
                    }
                } else {
                    JsToken::Bang
                }
            }
            '<' => {
                if self.peek(0) == Some('=') {
                    self.pos += 1;
                    JsToken::LtEq
                } else {
                    JsToken::Lt
                }
            }
            '>' => {
                if self.peek(0) == Some('=') {
                    self.pos += 1;
                    JsToken::GtEq
                } else {
                    JsToken::Gt
                }
            }
            '&' if self.peek(0) == Some('&') => {
                self.pos += 1;
                JsToken::AndAnd
            }
            '|' if self.peek(0) == Some('|') => {
                self.pos += 1;
                JsToken::OrOr
            }
            '"' | '\'' | '`' => self.lex_string(c)?,
            d if d.is_ascii_digit() => self.lex_number(d)?,
            id if is_ident_start(id) => self.lex_ident_or_keyword(id),
            other => return Err(format!("caractère JS inattendu: '{other}'")),
        };
        Ok(tok)
    }

    fn lex_string(&mut self, quote: char) -> Result<JsToken, String> {
        let mut s = String::new();
        while let Some(c) = self.consume() {
            if c == quote {
                return Ok(JsToken::String(s));
            }
            if c == '\\' {
                let esc = self
                    .consume()
                    .ok_or_else(|| "échappement non terminé".to_string())?;
                match esc {
                    'n' => s.push('\n'),
                    't' => s.push('\t'),
                    'r' => s.push('\r'),
                    '\\' => s.push('\\'),
                    '\'' => s.push('\''),
                    '"' => s.push('"'),
                    '`' => s.push('`'),
                    other => s.push(other),
                }
            } else {
                s.push(c);
            }
        }
        Err("chaîne JS non fermée".to_string())
    }

    fn lex_number(&mut self, first: char) -> Result<JsToken, String> {
        let mut raw = String::new();
        raw.push(first);
        if first == '0' && matches!(self.peek(0), Some('x') | Some('X')) {
            self.pos += 1;
            let mut hex = String::new();
            while let Some(d) = self.peek(0).filter(|c| c.is_ascii_hexdigit()) {
                self.pos += 1;
                hex.push(d);
            }
            let val = u64::from_str_radix(&hex, 16)
                .map_err(|_| format!("nombre hexadécimal invalide: 0x{hex}"))?;
            return Ok(JsToken::Number(val as f64));
        }

        while let Some(d) = self.peek(0).filter(|c| c.is_ascii_digit() || *c == '_') {
            self.pos += 1;
            if d != '_' {
                raw.push(d);
            }
        }
        if self.peek(0) == Some('.') && self.peek(1).is_some_and(|c| c.is_ascii_digit()) {
            raw.push(self.consume().unwrap());
            while let Some(d) = self.peek(0).filter(|c| c.is_ascii_digit()) {
                self.pos += 1;
                raw.push(d);
            }
        }
        if matches!(self.peek(0), Some('e') | Some('E')) {
            let off = if matches!(self.peek(1), Some('+') | Some('-')) {
                2
            } else {
                1
            };
            if self.peek(off).is_some_and(|c| c.is_ascii_digit()) {
                raw.push(self.consume().unwrap());
                if matches!(self.peek(0), Some('+') | Some('-')) {
                    raw.push(self.consume().unwrap());
                }
                while let Some(d) = self.peek(0).filter(|c| c.is_ascii_digit()) {
                    self.pos += 1;
                    raw.push(d);
                }
            }
        }
        let val = raw
            .parse::<f64>()
            .map_err(|_| format!("nombre invalide: {raw}"))?;
        Ok(JsToken::Number(val))
    }

    fn lex_ident_or_keyword(&mut self, first: char) -> JsToken {
        let mut ident = String::new();
        ident.push(first);
        while let Some(c) = self.peek(0).filter(|c| is_ident_continue(*c)) {
            self.pos += 1;
            ident.push(c);
        }
        match ident.as_str() {
            "true" => JsToken::True,
            "false" => JsToken::False,
            "null" => JsToken::Null,
            "undefined" => JsToken::Undefined,
            "let" => JsToken::Let,
            "const" => JsToken::Const,
            "var" => JsToken::Var,
            "function" => JsToken::Function,
            "return" => JsToken::Return,
            "if" => JsToken::If,
            "else" => JsToken::Else,
            "while" => JsToken::While,
            "for" => JsToken::For,
            "of" => JsToken::Of,
            "break" => JsToken::Break,
            "continue" => JsToken::Continue,
            "try" => JsToken::Try,
            "catch" => JsToken::Catch,
            "throw" => JsToken::Throw,
            "typeof" => JsToken::Typeof,
            "new" => JsToken::New,
            "instanceof" => JsToken::Instanceof,
            "in" => JsToken::In,
            _ => JsToken::Ident(ident),
        }
    }
}

#[inline]
fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || c == '$'
}

#[inline]
fn is_ident_continue(c: char) -> bool {
    is_ident_start(c) || c.is_ascii_digit()
}
