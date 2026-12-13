use std::collections::VecDeque;

use crate::dom::{Attribute, intern_attr_name};
use crate::entities::{MAX_ENTITY_NAME_LEN, lookup_entity};
use crate::input::InputStream;

/// Erreur de parsing non bloquante (conforme à la tolérance HTML5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub message: &'static str,
    pub line: usize,
    pub col: usize,
}

/// Token émis par le Tokenizer HTML5 vers le Tree Builder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    Doctype {
        name: Option<String>,
        public_id: Option<String>,
        system_id: Option<String>,
        force_quirks: bool,
    },
    StartTag {
        name: String,
        attributes: Vec<Attribute>,
        self_closing: bool,
    },
    EndTag {
        name: String,
        attributes: Vec<Attribute>,
        self_closing: bool,
    },
    Comment(String),
    Character(char),
    CharactersRange(usize, usize),
    EndOfFile,
}

/// États du Tokenizer HTML5 (WHATWG §13.2.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Data,
    Rcdata,
    Rawtext,
    ScriptData,
    Plaintext,
    TagOpen,
    EndTagOpen,
    TagName,
    RcdataLessThanSign,
    RcdataEndTagOpen,
    RcdataEndTagName,
    RawtextLessThanSign,
    RawtextEndTagOpen,
    RawtextEndTagName,
    ScriptDataLessThanSign,
    ScriptDataEndTagOpen,
    ScriptDataEndTagName,
    ScriptDataEscapeStart,
    ScriptDataEscapeStartDash,
    ScriptDataEscaped,
    ScriptDataEscapedDash,
    ScriptDataEscapedDashDash,
    ScriptDataEscapedLessThanSign,
    ScriptDataEscapedEndTagOpen,
    ScriptDataEscapedEndTagName,
    ScriptDataDoubleEscapeStart,
    ScriptDataDoubleEscaped,
    ScriptDataDoubleEscapedDash,
    ScriptDataDoubleEscapedDashDash,
    ScriptDataDoubleEscapedLessThanSign,
    ScriptDataDoubleEscapeEnd,
    BeforeAttributeName,
    AttributeName,
    AfterAttributeName,
    BeforeAttributeValue,
    AttributeValueDoubleQuoted,
    AttributeValueSingleQuoted,
    AttributeValueUnquoted,
    AfterAttributeValueQuoted,
    SelfClosingStartTag,
    BogusComment,
    MarkupDeclarationOpen,
    CommentStart,
    CommentStartDash,
    Comment,
    CommentLessThanSign,
    CommentLessThanSignBang,
    CommentLessThanSignBangDash,
    CommentLessThanSignBangDashDash,
    CommentEndDash,
    CommentEnd,
    CommentEndBang,
    CdataSection,
    CdataSectionBracket,
    CdataSectionEnd,
    Doctype,
    BeforeDoctypeName,
    DoctypeName,
    AfterDoctypeName,
    AfterDoctypePublicKeyword,
    BeforeDoctypePublicIdentifier,
    DoctypePublicIdentifierDoubleQuoted,
    DoctypePublicIdentifierSingleQuoted,
    AfterDoctypePublicIdentifier,
    BetweenDoctypePublicAndSystemIdentifiers,
    AfterDoctypeSystemKeyword,
    BeforeDoctypeSystemIdentifier,
    DoctypeSystemIdentifierDoubleQuoted,
    DoctypeSystemIdentifierSingleQuoted,
    AfterDoctypeSystemIdentifier,
    BogusDoctype,
    CharacterReference,
    NamedCharacterReference,
    AmbiguousAmpersand,
    NumericCharacterReference,
    HexadecimalCharacterReferenceStart,
    DecimalCharacterReferenceStart,
    HexadecimalCharacterReference,
    DecimalCharacterReference,
    NumericCharacterReferenceEnd,
}

#[derive(Debug, Clone)]
enum CurrentTag {
    Start {
        name: String,
        attributes: Vec<Attribute>,
        self_closing: bool,
    },
    End {
        name: String,
        attributes: Vec<Attribute>,
        self_closing: bool,
    },
}

#[derive(Debug, Clone, Default)]
struct CurrentDoctype {
    name: Option<String>,
    public_id: Option<String>,
    system_id: Option<String>,
    force_quirks: bool,
}

/// Machine à états du Tokenizer HTML5.
pub struct Tokenizer {
    stream: InputStream,
    state: State,
    return_state: State,
    pending_tokens: VecDeque<Token>,
    current_tag: Option<CurrentTag>,
    current_attr_name: String,
    current_attr_value: String,
    current_attr_duplicate: bool,
    current_comment: String,
    current_doctype: CurrentDoctype,
    temp_buffer: String,
    last_start_tag_name: String,
    pub errors: Vec<ParseError>,
    eof_emitted: bool,
    pub allow_cdata: bool,
}

impl Tokenizer {
    pub fn new(input: &str) -> Self {
        Self::from_stream(InputStream::new(input))
    }

    /// Crée un `Tokenizer` en mode streaming incrémental.
    pub fn new_streaming() -> Self {
        Self::from_stream(InputStream::new_streaming())
    }

    fn from_stream(stream: InputStream) -> Self {
        Self {
            stream,
            state: State::Data,
            return_state: State::Data,
            pending_tokens: VecDeque::new(),
            current_tag: None,
            current_attr_name: String::new(),
            current_attr_value: String::new(),
            current_attr_duplicate: false,
            current_comment: String::new(),
            current_doctype: CurrentDoctype::default(),
            temp_buffer: String::new(),
            last_start_tag_name: String::new(),
            errors: Vec::new(),
            eof_emitted: false,
            allow_cdata: false,
        }
    }

    /// Ajoute un chunk UTF-8 au flux du Tokenizer.
    pub fn push_str(&mut self, chunk: &str) {
        self.stream.push_str(chunk);
    }

    /// Signale la fin du flux au Tokenizer.
    pub fn finish(&mut self) {
        self.stream.finish();
    }

    /// Retourne la tranche texte correspondant à un `Token::CharactersRange(start, end)`.
    #[inline]
    pub fn slice(&self, start: usize, end: usize) -> &str {
        self.stream.slice(start, end)
    }

    /// Permet au Tree Builder de basculer l'état du Tokenizer (ex. `Rcdata` pour `<title>`).
    pub fn set_state(&mut self, state: State) {
        self.state = state;
    }

    /// Définit le dernier nom de balise ouvrante (utile pour les tests `lastStartTag`).
    pub fn set_last_start_tag(&mut self, name: &str) {
        self.last_start_tag_name = name.to_string();
    }

    /// Retourne le prochain `Token`, ou `None` si le flux streaming attend plus de données.
    pub fn try_next_token(&mut self) -> Option<Token> {
        let mut steps = 0usize;
        while self.pending_tokens.is_empty() {
            if self.eof_emitted {
                return Some(Token::EndOfFile);
            }
            if !self.stream.is_finished() && !self.stream.has_pending_data() {
                return None;
            }
            steps += 1;
            if steps > 500_000 {
                panic!("Infinite loop in tokenizer at state {:?}", self.state);
            }
            self.step();
        }
        self.pending_tokens.pop_front()
    }

    /// Retourne le prochain `Token`.
    pub fn next_token(&mut self) -> Token {
        let mut steps = 0usize;
        while self.pending_tokens.is_empty() {
            if self.eof_emitted {
                return Token::EndOfFile;
            }
            steps += 1;
            if steps > 500_000 {
                panic!("Infinite loop in tokenizer at state {:?}", self.state);
            }
            self.step();
        }
        self.pending_tokens.pop_front().unwrap_or(Token::EndOfFile)
    }

    /// Tokenise tout le flux d'un coup (utile pour les tests et le débogage).
    pub fn tokenize_all(&mut self) -> Vec<Token> {
        let mut tokens = Vec::new();
        loop {
            let tok = self.next_token();
            let is_eof = tok == Token::EndOfFile;
            tokens.push(tok);
            if is_eof {
                break;
            }
        }
        tokens
    }

    fn emit(&mut self, token: Token) {
        if matches!(token, Token::EndOfFile) {
            self.eof_emitted = true;
        }
        if let Token::StartTag { ref name, .. } = token {
            self.last_start_tag_name = name.clone();
        }
        self.pending_tokens.push_back(token);
    }

    fn emit_char(&mut self, c: char) {
        self.emit(Token::Character(c));
    }

    fn emit_current_tag(&mut self) {
        self.finish_current_attribute();
        if let Some(tag) = self.current_tag.take() {
            match tag {
                CurrentTag::Start {
                    name,
                    attributes,
                    self_closing,
                } => self.emit(Token::StartTag {
                    name,
                    attributes,
                    self_closing,
                }),
                CurrentTag::End {
                    name,
                    attributes,
                    self_closing,
                } => {
                    if !attributes.is_empty() {
                        self.error("end-tag-with-attributes");
                    }
                    if self_closing {
                        self.error("end-tag-with-trailing-solidus");
                    }
                    self.emit(Token::EndTag {
                        name,
                        attributes,
                        self_closing,
                    });
                }
            }
        }
    }

    fn emit_current_comment(&mut self) {
        let comment = std::mem::take(&mut self.current_comment);
        self.emit(Token::Comment(comment));
    }

    fn emit_current_doctype(&mut self) {
        let dt = std::mem::take(&mut self.current_doctype);
        self.emit(Token::Doctype {
            name: dt.name,
            public_id: dt.public_id,
            system_id: dt.system_id,
            force_quirks: dt.force_quirks,
        });
    }

    fn error(&mut self, message: &'static str) {
        self.errors.push(ParseError {
            message,
            line: self.stream.line,
            col: self.stream.col,
        });
    }

    fn start_new_attribute(&mut self) {
        self.finish_current_attribute();
        self.current_attr_name.clear();
        self.current_attr_value.clear();
        self.current_attr_duplicate = false;
    }

    fn finish_current_attribute(&mut self) {
        if self.current_attr_name.is_empty() {
            return;
        }
        let name = intern_attr_name(&self.current_attr_name);
        self.current_attr_name.clear();
        let value = std::mem::take(&mut self.current_attr_value);
        if let Some(tag) = &mut self.current_tag {
            let attrs = match tag {
                CurrentTag::Start { attributes, .. } | CurrentTag::End { attributes, .. } => {
                    attributes
                }
            };
            if attrs.iter().any(|a| a.name == name) {
                self.error("duplicate-attribute");
            } else {
                attrs.push(Attribute { name, value });
            }
        }
    }

    fn append_str_to_tag_name(&mut self, s: &str) {
        if let Some(tag) = &mut self.current_tag {
            match tag {
                CurrentTag::Start { name, .. } | CurrentTag::End { name, .. } => name.push_str(s),
            }
        }
    }

    fn append_to_tag_name(&mut self, c: char) {
        if let Some(tag) = &mut self.current_tag {
            match tag {
                CurrentTag::Start { name, .. } | CurrentTag::End { name, .. } => name.push(c),
            }
        }
    }

    fn is_appropriate_end_tag(&self) -> bool {
        match &self.current_tag {
            Some(CurrentTag::End { name, .. }) => {
                !self.last_start_tag_name.is_empty() && name == &self.last_start_tag_name
            }
            _ => false,
        }
    }

    fn consumed_as_part_of_attribute(&self) -> bool {
        matches!(
            self.return_state,
            State::AttributeValueDoubleQuoted
                | State::AttributeValueSingleQuoted
                | State::AttributeValueUnquoted
        )
    }

    fn flush_code_point_to_char_ref_target(&mut self, c: char) {
        if self.consumed_as_part_of_attribute() {
            self.current_attr_value.push(c);
        } else {
            self.emit_char(c);
        }
    }

    fn flush_temp_buffer_to_char_ref_target(&mut self) {
        let buf = std::mem::take(&mut self.temp_buffer);
        if self.consumed_as_part_of_attribute() {
            self.current_attr_value.push_str(&buf);
        } else {
            for c in buf.chars() {
                self.emit_char(c);
            }
        }
    }

    fn step(&mut self) {
        match self.state {
            State::Data => {
                if let Some((start, end)) = self.stream.consume_plain_ascii_run_range() {
                    self.emit(Token::CharactersRange(start, end));
                    return;
                }
                match self.stream.consume() {
                    Some('&') => {
                        self.return_state = State::Data;
                        self.state = State::CharacterReference;
                    }
                    Some('<') => self.state = State::TagOpen,
                    Some('\0') => {
                        self.error("unexpected-null-character");
                        self.emit_char('\0');
                    }
                    Some(c) => self.emit_char(c),
                    None => self.emit(Token::EndOfFile),
                }
            }

            State::Rcdata => {
                if let Some((start, end)) = self.stream.consume_plain_ascii_run_range() {
                    self.emit(Token::CharactersRange(start, end));
                    return;
                }
                match self.stream.consume() {
                    Some('&') => {
                        self.return_state = State::Rcdata;
                        self.state = State::CharacterReference;
                    }
                    Some('<') => self.state = State::RcdataLessThanSign,
                    Some('\0') => {
                        self.error("unexpected-null-character");
                        self.emit_char('\u{FFFD}');
                    }
                    Some(c) => self.emit_char(c),
                    None => self.emit(Token::EndOfFile),
                }
            }

            State::Rawtext => {
                if let Some((start, end)) = self.stream.consume_plain_ascii_run_range() {
                    self.emit(Token::CharactersRange(start, end));
                    return;
                }
                match self.stream.consume() {
                    Some('<') => self.state = State::RawtextLessThanSign,
                    Some('\0') => {
                        self.error("unexpected-null-character");
                        self.emit_char('\u{FFFD}');
                    }
                    Some(c) => self.emit_char(c),
                    None => self.emit(Token::EndOfFile),
                }
            }

            State::ScriptData => {
                if let Some((start, end)) = self.stream.consume_plain_ascii_run_range() {
                    self.emit(Token::CharactersRange(start, end));
                    return;
                }
                match self.stream.consume() {
                    Some('<') => self.state = State::ScriptDataLessThanSign,
                    Some('\0') => {
                        self.error("unexpected-null-character");
                        self.emit_char('\u{FFFD}');
                    }
                    Some(c) => self.emit_char(c),
                    None => self.emit(Token::EndOfFile),
                }
            }

            State::Plaintext => match self.stream.consume() {
                Some('\0') => {
                    self.error("unexpected-null-character");
                    self.emit_char('\u{FFFD}');
                }
                Some(c) => self.emit_char(c),
                None => self.emit(Token::EndOfFile),
            },

            State::TagOpen => match self.stream.consume() {
                Some('!') => self.state = State::MarkupDeclarationOpen,
                Some('/') => self.state = State::EndTagOpen,
                Some(c) if c.is_ascii_alphabetic() => {
                    self.current_tag = Some(CurrentTag::Start {
                        name: String::new(),
                        attributes: Vec::new(),
                        self_closing: false,
                    });
                    self.stream.reconsume();
                    self.state = State::TagName;
                }
                Some('?') => {
                    self.error("unexpected-question-mark-instead-of-tag-name");
                    self.current_comment.clear();
                    self.stream.reconsume();
                    self.state = State::BogusComment;
                }
                None => {
                    self.error("eof-before-tag-name");
                    self.emit_char('<');
                    self.emit(Token::EndOfFile);
                }
                Some(_) => {
                    self.error("invalid-first-character-of-tag-name");
                    self.emit_char('<');
                    self.stream.reconsume();
                    self.state = State::Data;
                }
            },

            State::EndTagOpen => match self.stream.consume() {
                Some(c) if c.is_ascii_alphabetic() => {
                    self.current_tag = Some(CurrentTag::End {
                        name: String::new(),
                        attributes: Vec::new(),
                        self_closing: false,
                    });
                    self.stream.reconsume();
                    self.state = State::TagName;
                }
                Some('>') => {
                    self.error("missing-end-tag-name");
                    self.state = State::Data;
                }
                None => {
                    self.error("eof-before-tag-name");
                    self.emit_char('<');
                    self.emit_char('/');
                    self.emit(Token::EndOfFile);
                }
                Some(_) => {
                    self.error("invalid-first-character-of-tag-name");
                    self.current_comment.clear();
                    self.stream.reconsume();
                    self.state = State::BogusComment;
                }
            },

            State::TagName => {
                if let Some(run) = self.stream.consume_lowercase_tag_run() {
                    let s = run.to_string();
                    self.append_str_to_tag_name(&s);
                    return;
                }
                match self.stream.consume() {
                    Some(c) if is_whitespace(c) => self.state = State::BeforeAttributeName,
                    Some('/') => self.state = State::SelfClosingStartTag,
                    Some('>') => {
                        self.state = State::Data;
                        self.emit_current_tag();
                    }
                    Some(c) if c.is_ascii_uppercase() => {
                        self.append_to_tag_name(c.to_ascii_lowercase());
                    }
                    Some('\0') => {
                        self.error("unexpected-null-character");
                        self.append_to_tag_name('\u{FFFD}');
                    }
                    Some(c) => self.append_to_tag_name(c),
                    None => {
                        self.error("eof-in-tag");
                        self.emit(Token::EndOfFile);
                    }
                }
            }

            // --- RCDATA / RAWTEXT / SCRIPT end tag handling ---
            State::RcdataLessThanSign => match self.stream.consume() {
                Some('/') => {
                    self.temp_buffer.clear();
                    self.state = State::RcdataEndTagOpen;
                }
                _ => {
                    self.emit_char('<');
                    self.stream.reconsume();
                    self.state = State::Rcdata;
                }
            },

            State::RcdataEndTagOpen => match self.stream.consume() {
                Some(c) if c.is_ascii_alphabetic() => {
                    self.current_tag = Some(CurrentTag::End {
                        name: String::new(),
                        attributes: Vec::new(),
                        self_closing: false,
                    });
                    self.stream.reconsume();
                    self.state = State::RcdataEndTagName;
                }
                _ => {
                    self.emit_char('<');
                    self.emit_char('/');
                    self.stream.reconsume();
                    self.state = State::Rcdata;
                }
            },

            State::RcdataEndTagName => self.handle_special_end_tag(State::Rcdata),

            State::RawtextLessThanSign => match self.stream.consume() {
                Some('/') => {
                    self.temp_buffer.clear();
                    self.state = State::RawtextEndTagOpen;
                }
                _ => {
                    self.emit_char('<');
                    self.stream.reconsume();
                    self.state = State::Rawtext;
                }
            },

            State::RawtextEndTagOpen => match self.stream.consume() {
                Some(c) if c.is_ascii_alphabetic() => {
                    self.current_tag = Some(CurrentTag::End {
                        name: String::new(),
                        attributes: Vec::new(),
                        self_closing: false,
                    });
                    self.stream.reconsume();
                    self.state = State::RawtextEndTagName;
                }
                _ => {
                    self.emit_char('<');
                    self.emit_char('/');
                    self.stream.reconsume();
                    self.state = State::Rawtext;
                }
            },

            State::RawtextEndTagName => self.handle_special_end_tag(State::Rawtext),

            State::ScriptDataLessThanSign => match self.stream.consume() {
                Some('/') => {
                    self.temp_buffer.clear();
                    self.state = State::ScriptDataEndTagOpen;
                }
                Some('!') => {
                    self.emit_char('<');
                    self.emit_char('!');
                    self.state = State::ScriptDataEscapeStart;
                }
                _ => {
                    self.emit_char('<');
                    self.stream.reconsume();
                    self.state = State::ScriptData;
                }
            },

            State::ScriptDataEndTagOpen => match self.stream.consume() {
                Some(c) if c.is_ascii_alphabetic() => {
                    self.current_tag = Some(CurrentTag::End {
                        name: String::new(),
                        attributes: Vec::new(),
                        self_closing: false,
                    });
                    self.stream.reconsume();
                    self.state = State::ScriptDataEndTagName;
                }
                _ => {
                    self.emit_char('<');
                    self.emit_char('/');
                    self.stream.reconsume();
                    self.state = State::ScriptData;
                }
            },

            State::ScriptDataEndTagName => self.handle_special_end_tag(State::ScriptData),

            State::ScriptDataEscapeStart => match self.stream.consume() {
                Some('-') => {
                    self.emit_char('-');
                    self.state = State::ScriptDataEscapeStartDash;
                }
                _ => {
                    self.stream.reconsume();
                    self.state = State::ScriptData;
                }
            },

            State::ScriptDataEscapeStartDash => match self.stream.consume() {
                Some('-') => {
                    self.emit_char('-');
                    self.state = State::ScriptDataEscapedDashDash;
                }
                _ => {
                    self.stream.reconsume();
                    self.state = State::ScriptData;
                }
            },

            State::ScriptDataEscaped => match self.stream.consume() {
                Some('-') => {
                    self.emit_char('-');
                    self.state = State::ScriptDataEscapedDash;
                }
                Some('<') => self.state = State::ScriptDataEscapedLessThanSign,
                Some('\0') => {
                    self.error("unexpected-null-character");
                    self.emit_char('\u{FFFD}');
                }
                Some(c) => self.emit_char(c),
                None => {
                    self.error("eof-in-script-html-comment-like-text");
                    self.emit(Token::EndOfFile);
                }
            },

            State::ScriptDataEscapedDash => match self.stream.consume() {
                Some('-') => {
                    self.emit_char('-');
                    self.state = State::ScriptDataEscapedDashDash;
                }
                Some('<') => self.state = State::ScriptDataEscapedLessThanSign,
                Some('\0') => {
                    self.error("unexpected-null-character");
                    self.emit_char('\u{FFFD}');
                    self.state = State::ScriptDataEscaped;
                }
                Some(c) => {
                    self.emit_char(c);
                    self.state = State::ScriptDataEscaped;
                }
                None => {
                    self.error("eof-in-script-html-comment-like-text");
                    self.emit(Token::EndOfFile);
                }
            },

            State::ScriptDataEscapedDashDash => match self.stream.consume() {
                Some('-') => self.emit_char('-'),
                Some('<') => self.state = State::ScriptDataEscapedLessThanSign,
                Some('>') => {
                    self.emit_char('>');
                    self.state = State::ScriptData;
                }
                Some('\0') => {
                    self.error("unexpected-null-character");
                    self.emit_char('\u{FFFD}');
                    self.state = State::ScriptDataEscaped;
                }
                Some(c) => {
                    self.emit_char(c);
                    self.state = State::ScriptDataEscaped;
                }
                None => {
                    self.error("eof-in-script-html-comment-like-text");
                    self.emit(Token::EndOfFile);
                }
            },

            State::ScriptDataEscapedLessThanSign => match self.stream.consume() {
                Some('/') => {
                    self.temp_buffer.clear();
                    self.state = State::ScriptDataEscapedEndTagOpen;
                }
                Some(c) if c.is_ascii_alphabetic() => {
                    self.temp_buffer.clear();
                    self.emit_char('<');
                    self.stream.reconsume();
                    self.state = State::ScriptDataDoubleEscapeStart;
                }
                _ => {
                    self.emit_char('<');
                    self.stream.reconsume();
                    self.state = State::ScriptDataEscaped;
                }
            },

            State::ScriptDataEscapedEndTagOpen => match self.stream.consume() {
                Some(c) if c.is_ascii_alphabetic() => {
                    self.current_tag = Some(CurrentTag::End {
                        name: String::new(),
                        attributes: Vec::new(),
                        self_closing: false,
                    });
                    self.stream.reconsume();
                    self.state = State::ScriptDataEscapedEndTagName;
                }
                _ => {
                    self.emit_char('<');
                    self.emit_char('/');
                    self.stream.reconsume();
                    self.state = State::ScriptDataEscaped;
                }
            },

            State::ScriptDataEscapedEndTagName => {
                self.handle_special_end_tag(State::ScriptDataEscaped)
            }

            State::ScriptDataDoubleEscapeStart => match self.stream.consume() {
                Some(c) if is_whitespace(c) || c == '/' || c == '>' => {
                    self.emit_char(c);
                    if self.temp_buffer == "script" {
                        self.state = State::ScriptDataDoubleEscaped;
                    } else {
                        self.state = State::ScriptDataEscaped;
                    }
                }
                Some(c) if c.is_ascii_uppercase() => {
                    self.temp_buffer.push(c.to_ascii_lowercase());
                    self.emit_char(c);
                }
                Some(c) if c.is_ascii_lowercase() => {
                    self.temp_buffer.push(c);
                    self.emit_char(c);
                }
                _ => {
                    self.stream.reconsume();
                    self.state = State::ScriptDataEscaped;
                }
            },

            State::ScriptDataDoubleEscaped => match self.stream.consume() {
                Some('-') => {
                    self.emit_char('-');
                    self.state = State::ScriptDataDoubleEscapedDash;
                }
                Some('<') => {
                    self.emit_char('<');
                    self.state = State::ScriptDataDoubleEscapedLessThanSign;
                }
                Some('\0') => {
                    self.error("unexpected-null-character");
                    self.emit_char('\u{FFFD}');
                }
                Some(c) => self.emit_char(c),
                None => {
                    self.error("eof-in-script-html-comment-like-text");
                    self.emit(Token::EndOfFile);
                }
            },

            State::ScriptDataDoubleEscapedDash => match self.stream.consume() {
                Some('-') => {
                    self.emit_char('-');
                    self.state = State::ScriptDataDoubleEscapedDashDash;
                }
                Some('<') => {
                    self.emit_char('<');
                    self.state = State::ScriptDataDoubleEscapedLessThanSign;
                }
                Some('\0') => {
                    self.error("unexpected-null-character");
                    self.emit_char('\u{FFFD}');
                    self.state = State::ScriptDataDoubleEscaped;
                }
                Some(c) => {
                    self.emit_char(c);
                    self.state = State::ScriptDataDoubleEscaped;
                }
                None => {
                    self.error("eof-in-script-html-comment-like-text");
                    self.emit(Token::EndOfFile);
                }
            },

            State::ScriptDataDoubleEscapedDashDash => match self.stream.consume() {
                Some('-') => self.emit_char('-'),
                Some('<') => {
                    self.emit_char('<');
                    self.state = State::ScriptDataDoubleEscapedLessThanSign;
                }
                Some('>') => {
                    self.emit_char('>');
                    self.state = State::ScriptData;
                }
                Some('\0') => {
                    self.error("unexpected-null-character");
                    self.emit_char('\u{FFFD}');
                    self.state = State::ScriptDataDoubleEscaped;
                }
                Some(c) => {
                    self.emit_char(c);
                    self.state = State::ScriptDataDoubleEscaped;
                }
                None => {
                    self.error("eof-in-script-html-comment-like-text");
                    self.emit(Token::EndOfFile);
                }
            },

            State::ScriptDataDoubleEscapedLessThanSign => match self.stream.consume() {
                Some('/') => {
                    self.temp_buffer.clear();
                    self.emit_char('/');
                    self.state = State::ScriptDataDoubleEscapeEnd;
                }
                _ => {
                    self.stream.reconsume();
                    self.state = State::ScriptDataDoubleEscaped;
                }
            },

            State::ScriptDataDoubleEscapeEnd => match self.stream.consume() {
                Some(c) if is_whitespace(c) || c == '/' || c == '>' => {
                    self.emit_char(c);
                    if self.temp_buffer == "script" {
                        self.state = State::ScriptDataEscaped;
                    } else {
                        self.state = State::ScriptDataDoubleEscaped;
                    }
                }
                Some(c) if c.is_ascii_uppercase() => {
                    self.temp_buffer.push(c.to_ascii_lowercase());
                    self.emit_char(c);
                }
                Some(c) if c.is_ascii_lowercase() => {
                    self.temp_buffer.push(c);
                    self.emit_char(c);
                }
                _ => {
                    self.stream.reconsume();
                    self.state = State::ScriptDataDoubleEscaped;
                }
            },

            // --- Attributs ---
            State::BeforeAttributeName => match self.stream.consume() {
                Some(c) if is_whitespace(c) => {}
                Some('/') | Some('>') | None => {
                    self.stream.reconsume();
                    self.state = State::AfterAttributeName;
                }
                Some('=') => {
                    self.error("unexpected-equals-sign-before-attribute-name");
                    self.start_new_attribute();
                    self.current_attr_name.push('=');
                    self.state = State::AttributeName;
                }
                Some(_) => {
                    self.start_new_attribute();
                    self.stream.reconsume();
                    self.state = State::AttributeName;
                }
            },

            State::AttributeName => match self.stream.consume() {
                Some(c) if is_whitespace(c) => {
                    self.state = State::AfterAttributeName;
                }
                Some('/') | Some('>') | None => {
                    self.stream.reconsume();
                    self.state = State::AfterAttributeName;
                }
                Some('=') => self.state = State::BeforeAttributeValue,
                Some(c) if c.is_ascii_uppercase() => {
                    self.current_attr_name.push(c.to_ascii_lowercase());
                }
                Some('\0') => {
                    self.error("unexpected-null-character");
                    self.current_attr_name.push('\u{FFFD}');
                }
                Some(c @ ('"' | '\'' | '<')) => {
                    self.error("unexpected-character-in-attribute-name");
                    self.current_attr_name.push(c);
                }
                Some(c) => self.current_attr_name.push(c),
            },

            State::AfterAttributeName => match self.stream.consume() {
                Some(c) if is_whitespace(c) => {}
                Some('/') => self.state = State::SelfClosingStartTag,
                Some('=') => self.state = State::BeforeAttributeValue,
                Some('>') => {
                    self.state = State::Data;
                    self.emit_current_tag();
                }
                None => {
                    self.error("eof-in-tag");
                    self.emit(Token::EndOfFile);
                }
                Some(_) => {
                    self.start_new_attribute();
                    self.stream.reconsume();
                    self.state = State::AttributeName;
                }
            },

            State::BeforeAttributeValue => match self.stream.consume() {
                Some(c) if is_whitespace(c) => {}
                Some('"') => self.state = State::AttributeValueDoubleQuoted,
                Some('\'') => self.state = State::AttributeValueSingleQuoted,
                Some('>') => {
                    self.error("missing-attribute-value");
                    self.state = State::Data;
                    self.emit_current_tag();
                }
                _ => {
                    self.stream.reconsume();
                    self.state = State::AttributeValueUnquoted;
                }
            },

            State::AttributeValueDoubleQuoted => {
                if let Some(run) = self.stream.consume_attr_dq_run() {
                    self.current_attr_value.push_str(run);
                    return;
                }
                match self.stream.consume() {
                    Some('"') => self.state = State::AfterAttributeValueQuoted,
                    Some('&') => {
                        self.return_state = State::AttributeValueDoubleQuoted;
                        self.state = State::CharacterReference;
                    }
                    Some('\0') => {
                        self.error("unexpected-null-character");
                        self.current_attr_value.push('\u{FFFD}');
                    }
                    Some(c) => self.current_attr_value.push(c),
                    None => {
                        self.error("eof-in-tag");
                        self.emit(Token::EndOfFile);
                    }
                }
            }

            State::AttributeValueSingleQuoted => match self.stream.consume() {
                Some('\'') => self.state = State::AfterAttributeValueQuoted,
                Some('&') => {
                    self.return_state = State::AttributeValueSingleQuoted;
                    self.state = State::CharacterReference;
                }
                Some('\0') => {
                    self.error("unexpected-null-character");
                    self.current_attr_value.push('\u{FFFD}');
                }
                Some(c) => self.current_attr_value.push(c),
                None => {
                    self.error("eof-in-tag");
                    self.emit(Token::EndOfFile);
                }
            },

            State::AttributeValueUnquoted => match self.stream.consume() {
                Some(c) if is_whitespace(c) => self.state = State::BeforeAttributeName,
                Some('&') => {
                    self.return_state = State::AttributeValueUnquoted;
                    self.state = State::CharacterReference;
                }
                Some('>') => {
                    self.state = State::Data;
                    self.emit_current_tag();
                }
                Some('\0') => {
                    self.error("unexpected-null-character");
                    self.current_attr_value.push('\u{FFFD}');
                }
                Some(c @ ('"' | '\'' | '<' | '=' | '`')) => {
                    self.error("unexpected-character-in-unquoted-attribute-value");
                    self.current_attr_value.push(c);
                }
                Some(c) => self.current_attr_value.push(c),
                None => {
                    self.error("eof-in-tag");
                    self.emit(Token::EndOfFile);
                }
            },

            State::AfterAttributeValueQuoted => match self.stream.consume() {
                Some(c) if is_whitespace(c) => self.state = State::BeforeAttributeName,
                Some('/') => self.state = State::SelfClosingStartTag,
                Some('>') => {
                    self.state = State::Data;
                    self.emit_current_tag();
                }
                None => {
                    self.error("eof-in-tag");
                    self.emit(Token::EndOfFile);
                }
                Some(_) => {
                    self.error("missing-whitespace-between-attributes");
                    self.stream.reconsume();
                    self.state = State::BeforeAttributeName;
                }
            },

            State::SelfClosingStartTag => match self.stream.consume() {
                Some('>') => {
                    if let Some(tag) = &mut self.current_tag {
                        match tag {
                            CurrentTag::Start { self_closing, .. }
                            | CurrentTag::End { self_closing, .. } => *self_closing = true,
                        }
                    }
                    self.state = State::Data;
                    self.emit_current_tag();
                }
                None => {
                    self.error("eof-in-tag");
                    self.emit(Token::EndOfFile);
                }
                Some(_) => {
                    self.error("unexpected-solidus-in-tag");
                    self.stream.reconsume();
                    self.state = State::BeforeAttributeName;
                }
            },

            // --- Commentaires & DOCTYPE ---
            State::BogusComment => match self.stream.consume() {
                Some('>') => {
                    self.state = State::Data;
                    self.emit_current_comment();
                }
                None => {
                    self.emit_current_comment();
                    self.emit(Token::EndOfFile);
                }
                Some('\0') => {
                    self.error("unexpected-null-character");
                    self.current_comment.push('\u{FFFD}');
                }
                Some(c) => self.current_comment.push(c),
            },

            State::MarkupDeclarationOpen => {
                if self.stream.starts_with_ascii_insensitive("--") {
                    self.stream.advance_by(2);
                    self.current_comment.clear();
                    self.state = State::CommentStart;
                } else if self.stream.starts_with_ascii_insensitive("doctype") {
                    self.stream.advance_by(7);
                    self.state = State::Doctype;
                } else if self.allow_cdata && self.stream.starts_with_ascii_insensitive("[CDATA[") {
                    self.stream.advance_by(7);
                    self.state = State::CdataSection;
                } else {
                    self.error("incorrectly-opened-comment");
                    self.current_comment.clear();
                    self.state = State::BogusComment;
                }
            }

            State::CdataSection => match self.stream.consume() {
                Some(']') => self.state = State::CdataSectionBracket,
                Some(c) => self.emit_char(c),
                None => {
                    self.error("eof-in-cdata");
                    self.emit(Token::EndOfFile);
                }
            },

            State::CdataSectionBracket => match self.stream.consume() {
                Some(']') => self.state = State::CdataSectionEnd,
                _ => {
                    self.emit_char(']');
                    self.stream.reconsume();
                    self.state = State::CdataSection;
                }
            },

            State::CdataSectionEnd => match self.stream.consume() {
                Some(']') => self.emit_char(']'),
                Some('>') => self.state = State::Data,
                _ => {
                    self.emit_char(']');
                    self.emit_char(']');
                    self.stream.reconsume();
                    self.state = State::CdataSection;
                }
            },

            State::CommentStart => match self.stream.consume() {
                Some('-') => self.state = State::CommentStartDash,
                Some('>') => {
                    self.error("abrupt-closing-of-empty-comment");
                    self.state = State::Data;
                    self.emit_current_comment();
                }
                _ => {
                    self.stream.reconsume();
                    self.state = State::Comment;
                }
            },

            State::CommentStartDash => match self.stream.consume() {
                Some('-') => self.state = State::CommentEnd,
                Some('>') => {
                    self.error("abrupt-closing-of-empty-comment");
                    self.state = State::Data;
                    self.emit_current_comment();
                }
                None => {
                    self.error("eof-in-comment");
                    self.emit_current_comment();
                    self.emit(Token::EndOfFile);
                }
                _ => {
                    self.current_comment.push('-');
                    self.stream.reconsume();
                    self.state = State::Comment;
                }
            },

            State::Comment => match self.stream.consume() {
                Some('<') => {
                    self.current_comment.push('<');
                    self.state = State::CommentLessThanSign;
                }
                Some('-') => self.state = State::CommentEndDash,
                Some('\0') => {
                    self.error("unexpected-null-character");
                    self.current_comment.push('\u{FFFD}');
                }
                Some(c) => self.current_comment.push(c),
                None => {
                    self.error("eof-in-comment");
                    self.emit_current_comment();
                    self.emit(Token::EndOfFile);
                }
            },

            State::CommentLessThanSign => match self.stream.consume() {
                Some('!') => {
                    self.current_comment.push('!');
                    self.state = State::CommentLessThanSignBang;
                }
                Some('<') => self.current_comment.push('<'),
                _ => {
                    self.stream.reconsume();
                    self.state = State::Comment;
                }
            },

            State::CommentLessThanSignBang => match self.stream.consume() {
                Some('-') => self.state = State::CommentLessThanSignBangDash,
                _ => {
                    self.stream.reconsume();
                    self.state = State::Comment;
                }
            },

            State::CommentLessThanSignBangDash => match self.stream.consume() {
                Some('-') => self.state = State::CommentLessThanSignBangDashDash,
                _ => {
                    self.stream.reconsume();
                    self.state = State::CommentEndDash;
                }
            },

            State::CommentLessThanSignBangDashDash => match self.stream.consume() {
                Some('>') | None => {
                    self.stream.reconsume();
                    self.state = State::CommentEnd;
                }
                _ => {
                    self.error("nested-comment");
                    self.stream.reconsume();
                    self.state = State::CommentEnd;
                }
            },

            State::CommentEndDash => match self.stream.consume() {
                Some('-') => self.state = State::CommentEnd,
                None => {
                    self.error("eof-in-comment");
                    self.emit_current_comment();
                    self.emit(Token::EndOfFile);
                }
                _ => {
                    self.current_comment.push('-');
                    self.stream.reconsume();
                    self.state = State::Comment;
                }
            },

            State::CommentEnd => match self.stream.consume() {
                Some('>') => {
                    self.state = State::Data;
                    self.emit_current_comment();
                }
                Some('!') => self.state = State::CommentEndBang,
                Some('-') => self.current_comment.push('-'),
                None => {
                    self.error("eof-in-comment");
                    self.emit_current_comment();
                    self.emit(Token::EndOfFile);
                }
                _ => {
                    self.current_comment.push_str("--");
                    self.stream.reconsume();
                    self.state = State::Comment;
                }
            },

            State::CommentEndBang => match self.stream.consume() {
                Some('-') => {
                    self.current_comment.push_str("--!");
                    self.state = State::CommentEndDash;
                }
                Some('>') => {
                    self.error("incorrectly-closed-comment");
                    self.state = State::Data;
                    self.emit_current_comment();
                }
                None => {
                    self.error("eof-in-comment");
                    self.emit_current_comment();
                    self.emit(Token::EndOfFile);
                }
                _ => {
                    self.current_comment.push_str("--!");
                    self.stream.reconsume();
                    self.state = State::Comment;
                }
            },

            State::Doctype => match self.stream.consume() {
                Some(c) if is_whitespace(c) => self.state = State::BeforeDoctypeName,
                Some('>') => {
                    self.stream.reconsume();
                    self.state = State::BeforeDoctypeName;
                }
                None => {
                    self.error("eof-in-doctype");
                    self.current_doctype = CurrentDoctype {
                        force_quirks: true,
                        ..Default::default()
                    };
                    self.emit_current_doctype();
                    self.emit(Token::EndOfFile);
                }
                _ => {
                    self.error("missing-whitespace-before-doctype-name");
                    self.stream.reconsume();
                    self.state = State::BeforeDoctypeName;
                }
            },

            State::BeforeDoctypeName => match self.stream.consume() {
                Some(c) if is_whitespace(c) => {}
                Some(c) if c.is_ascii_uppercase() => {
                    self.current_doctype = CurrentDoctype {
                        name: Some(c.to_ascii_lowercase().to_string()),
                        ..Default::default()
                    };
                    self.state = State::DoctypeName;
                }
                Some('\0') => {
                    self.error("unexpected-null-character");
                    self.current_doctype = CurrentDoctype {
                        name: Some("\u{FFFD}".to_string()),
                        ..Default::default()
                    };
                    self.state = State::DoctypeName;
                }
                Some('>') => {
                    self.error("missing-doctype-name");
                    self.current_doctype = CurrentDoctype {
                        force_quirks: true,
                        ..Default::default()
                    };
                    self.state = State::Data;
                    self.emit_current_doctype();
                }
                None => {
                    self.error("eof-in-doctype");
                    self.current_doctype = CurrentDoctype {
                        force_quirks: true,
                        ..Default::default()
                    };
                    self.emit_current_doctype();
                    self.emit(Token::EndOfFile);
                }
                Some(c) => {
                    self.current_doctype = CurrentDoctype {
                        name: Some(c.to_string()),
                        ..Default::default()
                    };
                    self.state = State::DoctypeName;
                }
            },

            State::DoctypeName => match self.stream.consume() {
                Some(c) if is_whitespace(c) => self.state = State::AfterDoctypeName,
                Some('>') => {
                    self.state = State::Data;
                    self.emit_current_doctype();
                }
                Some(c) if c.is_ascii_uppercase() => {
                    if let Some(name) = &mut self.current_doctype.name {
                        name.push(c.to_ascii_lowercase());
                    }
                }
                Some('\0') => {
                    self.error("unexpected-null-character");
                    if let Some(name) = &mut self.current_doctype.name {
                        name.push('\u{FFFD}');
                    }
                }
                Some(c) => {
                    if let Some(name) = &mut self.current_doctype.name {
                        name.push(c);
                    }
                }
                None => {
                    self.error("eof-in-doctype");
                    self.current_doctype.force_quirks = true;
                    self.emit_current_doctype();
                    self.emit(Token::EndOfFile);
                }
            },

            State::AfterDoctypeName => match self.stream.consume() {
                Some(c) if is_whitespace(c) => {}
                Some('>') => {
                    self.state = State::Data;
                    self.emit_current_doctype();
                }
                None => {
                    self.error("eof-in-doctype");
                    self.current_doctype.force_quirks = true;
                    self.emit_current_doctype();
                    self.emit(Token::EndOfFile);
                }
                _ => {
                    self.stream.reconsume();
                    if self.stream.starts_with_ascii_insensitive("public") {
                        self.stream.advance_by(6);
                        self.state = State::AfterDoctypePublicKeyword;
                    } else if self.stream.starts_with_ascii_insensitive("system") {
                        self.stream.advance_by(6);
                        self.state = State::AfterDoctypeSystemKeyword;
                    } else {
                        self.error("invalid-character-sequence-after-doctype-name");
                        self.current_doctype.force_quirks = true;
                        self.state = State::BogusDoctype;
                    }
                }
            },

            State::AfterDoctypePublicKeyword => match self.stream.consume() {
                Some(c) if is_whitespace(c) => self.state = State::BeforeDoctypePublicIdentifier,
                Some('"') => {
                    self.error("missing-whitespace-after-doctype-public-keyword");
                    self.current_doctype.public_id = Some(String::new());
                    self.state = State::DoctypePublicIdentifierDoubleQuoted;
                }
                Some('\'') => {
                    self.error("missing-whitespace-after-doctype-public-keyword");
                    self.current_doctype.public_id = Some(String::new());
                    self.state = State::DoctypePublicIdentifierSingleQuoted;
                }
                Some('>') => {
                    self.error("missing-doctype-public-identifier");
                    self.current_doctype.force_quirks = true;
                    self.state = State::Data;
                    self.emit_current_doctype();
                }
                None => {
                    self.error("eof-in-doctype");
                    self.current_doctype.force_quirks = true;
                    self.emit_current_doctype();
                    self.emit(Token::EndOfFile);
                }
                _ => {
                    self.error("missing-quote-before-doctype-public-identifier");
                    self.current_doctype.force_quirks = true;
                    self.state = State::BogusDoctype;
                }
            },

            State::BeforeDoctypePublicIdentifier => match self.stream.consume() {
                Some(c) if is_whitespace(c) => {}
                Some('"') => {
                    self.current_doctype.public_id = Some(String::new());
                    self.state = State::DoctypePublicIdentifierDoubleQuoted;
                }
                Some('\'') => {
                    self.current_doctype.public_id = Some(String::new());
                    self.state = State::DoctypePublicIdentifierSingleQuoted;
                }
                Some('>') => {
                    self.error("missing-doctype-public-identifier");
                    self.current_doctype.force_quirks = true;
                    self.state = State::Data;
                    self.emit_current_doctype();
                }
                None => {
                    self.error("eof-in-doctype");
                    self.current_doctype.force_quirks = true;
                    self.emit_current_doctype();
                    self.emit(Token::EndOfFile);
                }
                _ => {
                    self.error("missing-quote-before-doctype-public-identifier");
                    self.current_doctype.force_quirks = true;
                    self.state = State::BogusDoctype;
                }
            },

            State::DoctypePublicIdentifierDoubleQuoted => match self.stream.consume() {
                Some('"') => self.state = State::AfterDoctypePublicIdentifier,
                Some('\0') => {
                    self.error("unexpected-null-character");
                    if let Some(id) = &mut self.current_doctype.public_id {
                        id.push('\u{FFFD}');
                    }
                }
                Some('>') => {
                    self.error("abrupt-doctype-public-identifier");
                    self.current_doctype.force_quirks = true;
                    self.state = State::Data;
                    self.emit_current_doctype();
                }
                Some(c) => {
                    if let Some(id) = &mut self.current_doctype.public_id {
                        id.push(c);
                    }
                }
                None => {
                    self.error("eof-in-doctype");
                    self.current_doctype.force_quirks = true;
                    self.emit_current_doctype();
                    self.emit(Token::EndOfFile);
                }
            },

            State::DoctypePublicIdentifierSingleQuoted => match self.stream.consume() {
                Some('\'') => self.state = State::AfterDoctypePublicIdentifier,
                Some('\0') => {
                    self.error("unexpected-null-character");
                    if let Some(id) = &mut self.current_doctype.public_id {
                        id.push('\u{FFFD}');
                    }
                }
                Some('>') => {
                    self.error("abrupt-doctype-public-identifier");
                    self.current_doctype.force_quirks = true;
                    self.state = State::Data;
                    self.emit_current_doctype();
                }
                Some(c) => {
                    if let Some(id) = &mut self.current_doctype.public_id {
                        id.push(c);
                    }
                }
                None => {
                    self.error("eof-in-doctype");
                    self.current_doctype.force_quirks = true;
                    self.emit_current_doctype();
                    self.emit(Token::EndOfFile);
                }
            },

            State::AfterDoctypePublicIdentifier => match self.stream.consume() {
                Some(c) if is_whitespace(c) => {
                    self.state = State::BetweenDoctypePublicAndSystemIdentifiers;
                }
                Some('>') => {
                    self.state = State::Data;
                    self.emit_current_doctype();
                }
                Some('"') => {
                    self.error("missing-whitespace-between-doctype-public-and-system-identifiers");
                    self.current_doctype.system_id = Some(String::new());
                    self.state = State::DoctypeSystemIdentifierDoubleQuoted;
                }
                Some('\'') => {
                    self.error("missing-whitespace-between-doctype-public-and-system-identifiers");
                    self.current_doctype.system_id = Some(String::new());
                    self.state = State::DoctypeSystemIdentifierSingleQuoted;
                }
                None => {
                    self.error("eof-in-doctype");
                    self.current_doctype.force_quirks = true;
                    self.emit_current_doctype();
                    self.emit(Token::EndOfFile);
                }
                _ => {
                    self.error("missing-quote-before-doctype-system-identifier");
                    self.current_doctype.force_quirks = true;
                    self.state = State::BogusDoctype;
                }
            },

            State::BetweenDoctypePublicAndSystemIdentifiers => match self.stream.consume() {
                Some(c) if is_whitespace(c) => {}
                Some('>') => {
                    self.state = State::Data;
                    self.emit_current_doctype();
                }
                Some('"') => {
                    self.current_doctype.system_id = Some(String::new());
                    self.state = State::DoctypeSystemIdentifierDoubleQuoted;
                }
                Some('\'') => {
                    self.current_doctype.system_id = Some(String::new());
                    self.state = State::DoctypeSystemIdentifierSingleQuoted;
                }
                None => {
                    self.error("eof-in-doctype");
                    self.current_doctype.force_quirks = true;
                    self.emit_current_doctype();
                    self.emit(Token::EndOfFile);
                }
                _ => {
                    self.error("missing-quote-before-doctype-system-identifier");
                    self.current_doctype.force_quirks = true;
                    self.state = State::BogusDoctype;
                }
            },

            State::AfterDoctypeSystemKeyword => match self.stream.consume() {
                Some(c) if is_whitespace(c) => self.state = State::BeforeDoctypeSystemIdentifier,
                Some('"') => {
                    self.error("missing-whitespace-after-doctype-system-keyword");
                    self.current_doctype.system_id = Some(String::new());
                    self.state = State::DoctypeSystemIdentifierDoubleQuoted;
                }
                Some('\'') => {
                    self.error("missing-whitespace-after-doctype-system-keyword");
                    self.current_doctype.system_id = Some(String::new());
                    self.state = State::DoctypeSystemIdentifierSingleQuoted;
                }
                Some('>') => {
                    self.error("missing-doctype-system-identifier");
                    self.current_doctype.force_quirks = true;
                    self.state = State::Data;
                    self.emit_current_doctype();
                }
                None => {
                    self.error("eof-in-doctype");
                    self.current_doctype.force_quirks = true;
                    self.emit_current_doctype();
                    self.emit(Token::EndOfFile);
                }
                _ => {
                    self.error("missing-quote-before-doctype-system-identifier");
                    self.current_doctype.force_quirks = true;
                    self.state = State::BogusDoctype;
                }
            },

            State::BeforeDoctypeSystemIdentifier => match self.stream.consume() {
                Some(c) if is_whitespace(c) => {}
                Some('"') => {
                    self.current_doctype.system_id = Some(String::new());
                    self.state = State::DoctypeSystemIdentifierDoubleQuoted;
                }
                Some('\'') => {
                    self.current_doctype.system_id = Some(String::new());
                    self.state = State::DoctypeSystemIdentifierSingleQuoted;
                }
                Some('>') => {
                    self.error("missing-doctype-system-identifier");
                    self.current_doctype.force_quirks = true;
                    self.state = State::Data;
                    self.emit_current_doctype();
                }
                None => {
                    self.error("eof-in-doctype");
                    self.current_doctype.force_quirks = true;
                    self.emit_current_doctype();
                    self.emit(Token::EndOfFile);
                }
                _ => {
                    self.error("missing-quote-before-doctype-system-identifier");
                    self.current_doctype.force_quirks = true;
                    self.state = State::BogusDoctype;
                }
            },

            State::DoctypeSystemIdentifierDoubleQuoted => match self.stream.consume() {
                Some('"') => self.state = State::AfterDoctypeSystemIdentifier,
                Some('\0') => {
                    self.error("unexpected-null-character");
                    if let Some(id) = &mut self.current_doctype.system_id {
                        id.push('\u{FFFD}');
                    }
                }
                Some('>') => {
                    self.error("abrupt-doctype-system-identifier");
                    self.current_doctype.force_quirks = true;
                    self.state = State::Data;
                    self.emit_current_doctype();
                }
                Some(c) => {
                    if let Some(id) = &mut self.current_doctype.system_id {
                        id.push(c);
                    }
                }
                None => {
                    self.error("eof-in-doctype");
                    self.current_doctype.force_quirks = true;
                    self.emit_current_doctype();
                    self.emit(Token::EndOfFile);
                }
            },

            State::DoctypeSystemIdentifierSingleQuoted => match self.stream.consume() {
                Some('\'') => self.state = State::AfterDoctypeSystemIdentifier,
                Some('\0') => {
                    self.error("unexpected-null-character");
                    if let Some(id) = &mut self.current_doctype.system_id {
                        id.push('\u{FFFD}');
                    }
                }
                Some('>') => {
                    self.error("abrupt-doctype-system-identifier");
                    self.current_doctype.force_quirks = true;
                    self.state = State::Data;
                    self.emit_current_doctype();
                }
                Some(c) => {
                    if let Some(id) = &mut self.current_doctype.system_id {
                        id.push(c);
                    }
                }
                None => {
                    self.error("eof-in-doctype");
                    self.current_doctype.force_quirks = true;
                    self.emit_current_doctype();
                    self.emit(Token::EndOfFile);
                }
            },

            State::AfterDoctypeSystemIdentifier => match self.stream.consume() {
                Some(c) if is_whitespace(c) => {}
                Some('>') => {
                    self.state = State::Data;
                    self.emit_current_doctype();
                }
                None => {
                    self.error("eof-in-doctype");
                    self.current_doctype.force_quirks = true;
                    self.emit_current_doctype();
                    self.emit(Token::EndOfFile);
                }
                _ => {
                    self.error("unexpected-character-after-doctype-system-identifier");
                    self.state = State::BogusDoctype;
                }
            },

            State::BogusDoctype => match self.stream.consume() {
                Some('>') => {
                    self.state = State::Data;
                    self.emit_current_doctype();
                }
                None => {
                    self.emit_current_doctype();
                    self.emit(Token::EndOfFile);
                }
                _ => {}
            },

            // --- Références de caractères (&amp;, &#60;, &#x3C;) ---
            State::CharacterReference => {
                self.temp_buffer.clear();
                self.temp_buffer.push('&');
                match self.stream.consume() {
                    Some(c) if c.is_ascii_alphanumeric() => {
                        self.stream.reconsume();
                        self.state = State::NamedCharacterReference;
                    }
                    Some('#') => {
                        self.temp_buffer.push('#');
                        self.state = State::NumericCharacterReference;
                    }
                    _ => {
                        self.flush_temp_buffer_to_char_ref_target();
                        self.stream.reconsume();
                        self.state = self.return_state;
                    }
                }
            }

            State::NamedCharacterReference => {
                let mut candidate = String::new();
                for offset in 0..MAX_ENTITY_NAME_LEN {
                    match self.stream.peek_n(offset) {
                        Some(c) if c.is_ascii_alphanumeric() || c == ';' => {
                            candidate.push(c);
                            if c == ';' {
                                break;
                            }
                        }
                        _ => break,
                    }
                }

                let mut matched: Option<(usize, &'static str)> = None;
                for len in (1..=candidate.len()).rev() {
                    if let Some(decoded) = lookup_entity(&candidate[..len]) {
                        matched = Some((len, decoded));
                        break;
                    }
                }

                if let Some((len, decoded)) = matched {
                    self.stream.advance_by(len);
                    let key = &candidate[..len];
                    let ends_with_semi = key.ends_with(';');
                    if self.consumed_as_part_of_attribute()
                        && !ends_with_semi
                        && matches!(self.stream.peek(), Some(c) if c == '=' || c.is_ascii_alphanumeric())
                    {
                        self.temp_buffer.push_str(key);
                        self.flush_temp_buffer_to_char_ref_target();
                    } else {
                        if !ends_with_semi {
                            self.error("missing-semicolon-after-character-reference");
                        }
                        for ch in decoded.chars() {
                            self.flush_code_point_to_char_ref_target(ch);
                        }
                    }
                    self.state = self.return_state;
                } else {
                    self.flush_temp_buffer_to_char_ref_target();
                    self.state = State::AmbiguousAmpersand;
                }
            }

            State::AmbiguousAmpersand => match self.stream.consume() {
                Some(c) if c.is_ascii_alphanumeric() => {
                    self.flush_code_point_to_char_ref_target(c);
                }
                Some(';') => {
                    self.error("unknown-named-character-reference");
                    self.stream.reconsume();
                    self.state = self.return_state;
                }
                _ => {
                    self.stream.reconsume();
                    self.state = self.return_state;
                }
            },

            State::NumericCharacterReference => match self.stream.consume() {
                Some(c @ ('x' | 'X')) => {
                    self.temp_buffer.push(c);
                    self.state = State::HexadecimalCharacterReferenceStart;
                }
                _ => {
                    self.stream.reconsume();
                    self.state = State::DecimalCharacterReferenceStart;
                }
            },

            State::HexadecimalCharacterReferenceStart => match self.stream.peek() {
                Some(c) if c.is_ascii_hexdigit() => {
                    self.state = State::HexadecimalCharacterReference;
                }
                _ => {
                    self.error("absence-of-digits-in-numeric-character-reference");
                    self.flush_temp_buffer_to_char_ref_target();
                    self.state = self.return_state;
                }
            },

            State::DecimalCharacterReferenceStart => match self.stream.peek() {
                Some(c) if c.is_ascii_digit() => {
                    self.state = State::DecimalCharacterReference;
                }
                _ => {
                    self.error("absence-of-digits-in-numeric-character-reference");
                    self.flush_temp_buffer_to_char_ref_target();
                    self.state = self.return_state;
                }
            },

            State::HexadecimalCharacterReference => {
                let mut value: u32 = 0;
                while let Some(c) = self.stream.peek() {
                    if let Some(digit) = c.to_digit(16) {
                        value = value.saturating_mul(16).saturating_add(digit);
                        self.stream.consume();
                    } else {
                        break;
                    }
                }
                if self.stream.peek() == Some(';') {
                    self.stream.consume();
                } else {
                    self.error("missing-semicolon-after-character-reference");
                }
                let ch = decode_numeric_code_point(value);
                self.flush_code_point_to_char_ref_target(ch);
                self.state = self.return_state;
            }

            State::DecimalCharacterReference => {
                let mut value: u32 = 0;
                while let Some(c) = self.stream.peek() {
                    if let Some(digit) = c.to_digit(10) {
                        value = value.saturating_mul(10).saturating_add(digit);
                        self.stream.consume();
                    } else {
                        break;
                    }
                }
                if self.stream.peek() == Some(';') {
                    self.stream.consume();
                } else {
                    self.error("missing-semicolon-after-character-reference");
                }
                let ch = decode_numeric_code_point(value);
                self.flush_code_point_to_char_ref_target(ch);
                self.state = self.return_state;
            }

            State::NumericCharacterReferenceEnd => {
                self.state = self.return_state;
            }
        }
    }

    fn handle_special_end_tag(&mut self, fallback_state: State) {
        match self.stream.consume() {
            Some(c) if is_whitespace(c) && self.is_appropriate_end_tag() => {
                self.state = State::BeforeAttributeName;
            }
            Some('/') if self.is_appropriate_end_tag() => {
                self.state = State::SelfClosingStartTag;
            }
            Some('>') if self.is_appropriate_end_tag() => {
                self.state = State::Data;
                self.emit_current_tag();
            }
            Some(c) if c.is_ascii_uppercase() => {
                self.append_to_tag_name(c.to_ascii_lowercase());
                self.temp_buffer.push(c);
            }
            Some(c) if c.is_ascii_lowercase() => {
                self.append_to_tag_name(c);
                self.temp_buffer.push(c);
            }
            _ => {
                self.current_tag = None;
                self.emit_char('<');
                self.emit_char('/');
                let buf = std::mem::take(&mut self.temp_buffer);
                for ch in buf.chars() {
                    self.emit_char(ch);
                }
                self.stream.reconsume();
                self.state = fallback_state;
            }
        }
    }
}

fn is_whitespace(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{000C}' | ' ')
}

fn decode_numeric_code_point(cp: u32) -> char {
    match cp {
        0x00 | 0x11_0000.. => '\u{FFFD}',
        0x80 => '\u{20AC}',
        0x82 => '\u{201A}',
        0x83 => '\u{0192}',
        0x84 => '\u{201E}',
        0x85 => '\u{2026}',
        0x86 => '\u{2020}',
        0x87 => '\u{2021}',
        0x88 => '\u{02C6}',
        0x89 => '\u{2030}',
        0x8A => '\u{0160}',
        0x8B => '\u{2039}',
        0x8C => '\u{0152}',
        0x8E => '\u{017D}',
        0x91 => '\u{2018}',
        0x92 => '\u{2019}',
        0x93 => '\u{201C}',
        0x94 => '\u{201D}',
        0x95 => '\u{2022}',
        0x96 => '\u{2013}',
        0x97 => '\u{2014}',
        0x98 => '\u{02DC}',
        0x99 => '\u{2122}',
        0x9A => '\u{0161}',
        0x9B => '\u{203A}',
        0x9C => '\u{0153}',
        0x9E => '\u{017E}',
        0x9F => '\u{0178}',
        0xD800..=0xDFFF => '\u{FFFD}',
        _ => char::from_u32(cp).unwrap_or('\u{FFFD}'),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tokenize_simple_tag_and_attrs() {
        let mut tok = Tokenizer::new("<div id=\"main\" class='box' data-x=42>Salut</div>");
        let tokens = tok.tokenize_all();
        assert_eq!(
            tokens[0],
            Token::StartTag {
                name: "div".into(),
                attributes: vec![
                    Attribute {
                        name: intern_attr_name("id"),
                        value: "main".into()
                    },
                    Attribute {
                        name: intern_attr_name("class"),
                        value: "box".into()
                    },
                    Attribute {
                        name: intern_attr_name("data-x"),
                        value: "42".into()
                    },
                ],
                self_closing: false,
            }
        );
        assert_eq!(tokens[1], Token::CharactersRange(37, 42));
        assert_eq!(tok.slice(37, 42), "Salut");
        assert_eq!(
            tokens[2],
            Token::EndTag {
                name: "div".into(),
                attributes: vec![],
                self_closing: false,
            }
        );
        assert_eq!(tokens[3], Token::EndOfFile);
    }

    #[test]
    fn test_tokenize_entities_and_comment() {
        let mut tok = Tokenizer::new("<!-- note -->5 &lt; 6 &amp; &#x2764;");
        let tokens = tok.tokenize_all();
        assert_eq!(tokens[0], Token::Comment(" note ".into()));
        let mut text = String::new();
        for t in &tokens {
            match t {
                Token::Character(c) => text.push(*c),
                Token::CharactersRange(start, end) => text.push_str(tok.slice(*start, *end)),
                _ => {}
            }
        }
        assert_eq!(text, "5 < 6 & ❤");
    }

    #[test]
    fn test_tokenize_doctype() {
        let mut tok = Tokenizer::new("<!DOCTYPE html>");
        let tokens = tok.tokenize_all();
        assert_eq!(
            tokens[0],
            Token::Doctype {
                name: Some("html".into()),
                public_id: None,
                system_id: None,
                force_quirks: false,
            }
        );
    }
}
