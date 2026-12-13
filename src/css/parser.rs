use crate::css::selector::{SelectorList, parse_selector_list};
use crate::css::tokenizer::{CssToken, CssTokenizer};
use crate::dom::{Document, NodeData, NodeId};

/// Couleur RGBA 8 bits par canal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Parse `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`.
    pub fn from_hex(hex: &str) -> Option<Self> {
        let bytes = hex.as_bytes();
        let hex_nibble = |b: u8| -> Option<u8> {
            match b {
                b'0'..=b'9' => Some(b - b'0'),
                b'a'..=b'f' => Some(b - b'a' + 10),
                b'A'..=b'F' => Some(b - b'A' + 10),
                _ => None,
            }
        };
        let hex_byte =
            |hi: u8, lo: u8| -> Option<u8> { Some((hex_nibble(hi)? << 4) | hex_nibble(lo)?) };

        match bytes.len() {
            3 => {
                let r = hex_nibble(bytes[0])? * 17;
                let g = hex_nibble(bytes[1])? * 17;
                let b = hex_nibble(bytes[2])? * 17;
                Some(Self::rgb(r, g, b))
            }
            4 => {
                let r = hex_nibble(bytes[0])? * 17;
                let g = hex_nibble(bytes[1])? * 17;
                let b = hex_nibble(bytes[2])? * 17;
                let a = hex_nibble(bytes[3])? * 17;
                Some(Self::rgba(r, g, b, a))
            }
            6 => Some(Self::rgb(
                hex_byte(bytes[0], bytes[1])?,
                hex_byte(bytes[2], bytes[3])?,
                hex_byte(bytes[4], bytes[5])?,
            )),
            8 => Some(Self::rgba(
                hex_byte(bytes[0], bytes[1])?,
                hex_byte(bytes[2], bytes[3])?,
                hex_byte(bytes[4], bytes[5])?,
                hex_byte(bytes[6], bytes[7])?,
            )),
            _ => None,
        }
    }

    pub fn from_named(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "transparent" => Some(Self::rgba(0, 0, 0, 0)),
            "aliceblue" => Some(Self::rgb(240, 248, 255)),
            "antiquewhite" => Some(Self::rgb(250, 235, 215)),
            "aqua" | "cyan" => Some(Self::rgb(0, 255, 255)),
            "aquamarine" => Some(Self::rgb(127, 255, 212)),
            "azure" => Some(Self::rgb(240, 255, 255)),
            "beige" => Some(Self::rgb(245, 245, 220)),
            "bisque" => Some(Self::rgb(255, 228, 196)),
            "black" => Some(Self::rgb(0, 0, 0)),
            "blanchedalmond" => Some(Self::rgb(255, 235, 205)),
            "blue" => Some(Self::rgb(0, 0, 255)),
            "blueviolet" => Some(Self::rgb(138, 43, 226)),
            "brown" => Some(Self::rgb(165, 42, 42)),
            "burlywood" => Some(Self::rgb(222, 184, 135)),
            "cadetblue" => Some(Self::rgb(95, 158, 160)),
            "chartreuse" => Some(Self::rgb(127, 255, 0)),
            "chocolate" => Some(Self::rgb(210, 105, 30)),
            "coral" => Some(Self::rgb(255, 127, 80)),
            "cornflowerblue" => Some(Self::rgb(100, 149, 237)),
            "cornsilk" => Some(Self::rgb(255, 248, 220)),
            "crimson" => Some(Self::rgb(220, 20, 60)),
            "darkblue" => Some(Self::rgb(0, 0, 139)),
            "darkcyan" => Some(Self::rgb(0, 139, 139)),
            "darkgoldenrod" => Some(Self::rgb(184, 134, 11)),
            "darkgray" | "darkgrey" => Some(Self::rgb(169, 169, 169)),
            "darkgreen" => Some(Self::rgb(0, 100, 0)),
            "darkkhaki" => Some(Self::rgb(189, 183, 107)),
            "darkmagenta" => Some(Self::rgb(139, 0, 139)),
            "darkolivegreen" => Some(Self::rgb(85, 107, 47)),
            "darkorange" => Some(Self::rgb(255, 140, 0)),
            "darkorchid" => Some(Self::rgb(153, 50, 204)),
            "darkred" => Some(Self::rgb(139, 0, 0)),
            "darksalmon" => Some(Self::rgb(233, 150, 122)),
            "darkseagreen" => Some(Self::rgb(143, 188, 143)),
            "darkslateblue" => Some(Self::rgb(72, 61, 139)),
            "darkslategray" | "darkslategrey" => Some(Self::rgb(47, 79, 79)),
            "darkturquoise" => Some(Self::rgb(0, 206, 209)),
            "darkviolet" => Some(Self::rgb(148, 0, 211)),
            "deeppink" => Some(Self::rgb(255, 20, 147)),
            "deepskyblue" => Some(Self::rgb(0, 191, 255)),
            "dimgray" | "dimgrey" => Some(Self::rgb(105, 105, 105)),
            "dodgerblue" => Some(Self::rgb(30, 144, 255)),
            "firebrick" => Some(Self::rgb(178, 34, 34)),
            "floralwhite" => Some(Self::rgb(255, 250, 240)),
            "forestgreen" => Some(Self::rgb(34, 139, 34)),
            "fuchsia" | "magenta" => Some(Self::rgb(255, 0, 255)),
            "gainsboro" => Some(Self::rgb(220, 220, 220)),
            "ghostwhite" => Some(Self::rgb(248, 248, 255)),
            "gold" => Some(Self::rgb(255, 215, 0)),
            "goldenrod" => Some(Self::rgb(218, 165, 32)),
            "gray" | "grey" => Some(Self::rgb(128, 128, 128)),
            "green" => Some(Self::rgb(0, 128, 0)),
            "greenyellow" => Some(Self::rgb(173, 255, 47)),
            "honeydew" => Some(Self::rgb(240, 255, 240)),
            "hotpink" => Some(Self::rgb(255, 105, 180)),
            "indianred" => Some(Self::rgb(205, 92, 92)),
            "indigo" => Some(Self::rgb(75, 0, 130)),
            "ivory" => Some(Self::rgb(255, 255, 240)),
            "khaki" => Some(Self::rgb(240, 230, 140)),
            "lavender" => Some(Self::rgb(230, 230, 250)),
            "lavenderblush" => Some(Self::rgb(255, 240, 245)),
            "lawngreen" => Some(Self::rgb(124, 252, 0)),
            "lemonchiffon" => Some(Self::rgb(255, 250, 205)),
            "lightblue" => Some(Self::rgb(173, 216, 230)),
            "lightcoral" => Some(Self::rgb(240, 128, 128)),
            "lightcyan" => Some(Self::rgb(224, 255, 255)),
            "lightgoldenrodyellow" => Some(Self::rgb(250, 250, 210)),
            "lightgray" | "lightgrey" => Some(Self::rgb(211, 211, 211)),
            "lightgreen" => Some(Self::rgb(144, 238, 144)),
            "lightpink" => Some(Self::rgb(255, 182, 193)),
            "lightsalmon" => Some(Self::rgb(255, 160, 122)),
            "lightseagreen" => Some(Self::rgb(32, 178, 170)),
            "lightskyblue" => Some(Self::rgb(135, 206, 250)),
            "lightslategray" | "lightslategrey" => Some(Self::rgb(119, 136, 153)),
            "lightsteelblue" => Some(Self::rgb(176, 196, 222)),
            "lightyellow" => Some(Self::rgb(255, 255, 224)),
            "lime" => Some(Self::rgb(0, 255, 0)),
            "limegreen" => Some(Self::rgb(50, 205, 50)),
            "linen" => Some(Self::rgb(250, 240, 230)),
            "maroon" => Some(Self::rgb(128, 0, 0)),
            "mediumaquamarine" => Some(Self::rgb(102, 205, 170)),
            "mediumblue" => Some(Self::rgb(0, 0, 205)),
            "mediumorchid" => Some(Self::rgb(186, 85, 211)),
            "mediumpurple" => Some(Self::rgb(147, 112, 219)),
            "mediumseagreen" => Some(Self::rgb(60, 179, 113)),
            "mediumslateblue" => Some(Self::rgb(123, 104, 238)),
            "mediumspringgreen" => Some(Self::rgb(0, 250, 154)),
            "mediumturquoise" => Some(Self::rgb(72, 209, 204)),
            "mediumvioletred" => Some(Self::rgb(199, 21, 133)),
            "midnightblue" => Some(Self::rgb(25, 25, 112)),
            "mintcream" => Some(Self::rgb(245, 255, 250)),
            "mistyrose" => Some(Self::rgb(255, 228, 225)),
            "moccasin" => Some(Self::rgb(255, 228, 181)),
            "navajowhite" => Some(Self::rgb(255, 222, 173)),
            "navy" => Some(Self::rgb(0, 0, 128)),
            "oldlace" => Some(Self::rgb(253, 245, 230)),
            "olive" => Some(Self::rgb(128, 128, 0)),
            "olivedrab" => Some(Self::rgb(107, 142, 35)),
            "orange" => Some(Self::rgb(255, 165, 0)),
            "orangered" => Some(Self::rgb(255, 69, 0)),
            "orchid" => Some(Self::rgb(218, 112, 214)),
            "palegoldenrod" => Some(Self::rgb(238, 232, 170)),
            "palegreen" => Some(Self::rgb(152, 251, 152)),
            "paleturquoise" => Some(Self::rgb(175, 238, 238)),
            "palevioletred" => Some(Self::rgb(219, 112, 147)),
            "papayawhip" => Some(Self::rgb(255, 239, 213)),
            "peachpuff" => Some(Self::rgb(255, 218, 185)),
            "peru" => Some(Self::rgb(205, 133, 63)),
            "pink" => Some(Self::rgb(255, 192, 203)),
            "plum" => Some(Self::rgb(221, 160, 221)),
            "powderblue" => Some(Self::rgb(176, 224, 230)),
            "purple" => Some(Self::rgb(128, 0, 128)),
            "rebeccapurple" => Some(Self::rgb(102, 51, 153)),
            "red" => Some(Self::rgb(255, 0, 0)),
            "rosybrown" => Some(Self::rgb(188, 143, 143)),
            "royalblue" => Some(Self::rgb(65, 105, 225)),
            "saddlebrown" => Some(Self::rgb(139, 69, 19)),
            "salmon" => Some(Self::rgb(250, 128, 114)),
            "sandybrown" => Some(Self::rgb(244, 164, 96)),
            "seagreen" => Some(Self::rgb(46, 139, 87)),
            "seashell" => Some(Self::rgb(255, 245, 238)),
            "sienna" => Some(Self::rgb(160, 82, 45)),
            "silver" => Some(Self::rgb(192, 192, 192)),
            "skyblue" => Some(Self::rgb(135, 206, 235)),
            "slateblue" => Some(Self::rgb(106, 90, 205)),
            "slategray" | "slategrey" => Some(Self::rgb(112, 128, 144)),
            "snow" => Some(Self::rgb(255, 250, 250)),
            "springgreen" => Some(Self::rgb(0, 255, 127)),
            "steelblue" => Some(Self::rgb(70, 130, 180)),
            "tan" => Some(Self::rgb(210, 180, 140)),
            "teal" => Some(Self::rgb(0, 128, 128)),
            "thistle" => Some(Self::rgb(216, 191, 216)),
            "tomato" => Some(Self::rgb(255, 99, 71)),
            "turquoise" => Some(Self::rgb(64, 224, 208)),
            "violet" => Some(Self::rgb(238, 130, 238)),
            "wheat" => Some(Self::rgb(245, 222, 179)),
            "white" => Some(Self::rgb(255, 255, 255)),
            "whitesmoke" => Some(Self::rgb(245, 245, 245)),
            "yellow" => Some(Self::rgb(255, 255, 0)),
            "yellowgreen" => Some(Self::rgb(154, 205, 50)),
            _ => None,
        }
    }
}

/// Unité de longueur CSS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LengthUnit {
    Px,
    Em,
    Rem,
    Vw,
    Vh,
    Vmin,
    Vmax,
    Pt,
    Cm,
    Mm,
    In,
}

impl LengthUnit {
    pub fn parse(unit: &str) -> Option<Self> {
        match unit.to_ascii_lowercase().as_str() {
            "px" => Some(Self::Px),
            "em" => Some(Self::Em),
            "rem" => Some(Self::Rem),
            "vw" => Some(Self::Vw),
            "vh" => Some(Self::Vh),
            "vmin" => Some(Self::Vmin),
            "vmax" => Some(Self::Vmax),
            "pt" => Some(Self::Pt),
            "cm" => Some(Self::Cm),
            "mm" => Some(Self::Mm),
            "in" => Some(Self::In),
            _ => None,
        }
    }
}

/// Valeur CSS typée produite par le parseur de déclarations.
#[derive(Debug, Clone, PartialEq)]
pub enum CssValue {
    Keyword(String),
    Color(Color),
    Length(f64, LengthUnit),
    Percentage(f64),
    Number(f64),
    String(String),
    Url(String),
    Function { name: String, args: Vec<CssValue> },
    List(Vec<CssValue>),
    Raw(Vec<CssToken>),
}

/// Déclaration CSS `property: value [!important];`.
#[derive(Debug, Clone, PartialEq)]
pub struct Declaration {
    pub property: String,
    pub value: CssValue,
    pub raw_tokens: Vec<CssToken>,
    pub important: bool,
}

/// Règle de style qualifiée `selectors { declarations }`.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleRule {
    pub selectors: SelectorList,
    pub declarations: Vec<Declaration>,
}

/// Contenu du bloc d'une *at-rule* (`@media`, `@import`, etc.).
#[derive(Debug, Clone, PartialEq)]
pub enum AtRuleBlock {
    Rules(Vec<CssRule>),
    Declarations(Vec<Declaration>),
    Raw(Vec<CssToken>),
}

/// *At-rule* CSS (`@media ... { ... }`, `@import ...;`, etc.).
#[derive(Debug, Clone, PartialEq)]
pub struct AtRule {
    pub name: String,
    pub prelude: Vec<CssToken>,
    pub block: Option<AtRuleBlock>,
}

/// Règle de premier niveau dans une feuille de style.
#[derive(Debug, Clone, PartialEq)]
pub enum CssRule {
    Style(StyleRule),
    At(AtRule),
}

/// Feuille de style CSS complète.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stylesheet {
    pub rules: Vec<CssRule>,
}

/// Styles extraits automatiquement d'un `Document` HTML (`<style>` + `style="..."`).
#[derive(Debug, Clone, Default)]
pub struct DocumentStyles {
    pub stylesheets: Vec<Stylesheet>,
    pub inline_styles: Vec<(NodeId, Vec<Declaration>)>,
}

/// Parse une feuille de style CSS complète.
pub fn parse_stylesheet(input: &str) -> Stylesheet {
    let tokens = CssTokenizer::tokenize(input);
    let mut parser = CssParser {
        tokens: &tokens,
        pos: 0,
    };
    Stylesheet {
        rules: parser.parse_rule_list(false),
    }
}

/// Parse une liste de déclarations inline (attribut HTML `style="..."`).
pub fn parse_inline_style(input: &str) -> Vec<Declaration> {
    let tokens = CssTokenizer::tokenize(input);
    let mut parser = CssParser {
        tokens: &tokens,
        pos: 0,
    };
    parser.parse_declaration_list()
}

/// Extrait toutes les balises `<style>` et tous les attributs `style="..."` du DOM.
pub fn extract_document_styles(doc: &Document) -> DocumentStyles {
    let mut result = DocumentStyles::default();
    collect_styles_recursive(doc, doc.root, &mut result);
    result
}

fn collect_styles_recursive(doc: &Document, node: NodeId, out: &mut DocumentStyles) {
    let n = doc.get(node);
    if let NodeData::Element {
        tag_name,
        attributes,
        ..
    } = &n.data
    {
        if tag_name.eq_ignore_ascii_case("style") {
            let mut css_text = String::new();
            for child in doc.children(node) {
                if let Some(txt) = doc.node_text(child) {
                    css_text.push_str(txt);
                }
            }
            if !css_text.trim().is_empty() {
                out.stylesheets.push(parse_stylesheet(&css_text));
            }
        }
        if let Some(inline) = attributes.iter().find(|a| a.name == "style")
            && !inline.value.trim().is_empty()
        {
            let decls = parse_inline_style(&inline.value);
            if !decls.is_empty() {
                out.inline_styles.push((node, decls));
            }
        }
    }

    for child in doc.children(node) {
        collect_styles_recursive(doc, child, out);
    }
}

struct CssParser<'a> {
    tokens: &'a [CssToken],
    pos: usize,
}

impl<'a> CssParser<'a> {
    #[inline]
    fn peek(&self) -> Option<&CssToken> {
        self.tokens.get(self.pos)
    }

    #[inline]
    fn consume(&mut self) -> Option<&CssToken> {
        let tok = self.tokens.get(self.pos)?;
        self.pos += 1;
        Some(tok)
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(CssToken::Whitespace)) {
            self.pos += 1;
        }
    }

    fn parse_rule_list(&mut self, stop_at_right_brace: bool) -> Vec<CssRule> {
        let mut rules = Vec::new();
        while let Some(tok) = self.peek() {
            match tok {
                CssToken::Whitespace | CssToken::Cdo | CssToken::Cdc => {
                    self.pos += 1;
                }
                CssToken::RightBrace if stop_at_right_brace => {
                    self.pos += 1;
                    break;
                }
                CssToken::AtKeyword(_) => {
                    if let Some(at_rule) = self.parse_at_rule() {
                        rules.push(CssRule::At(at_rule));
                    }
                }
                _ => {
                    if let Some(style_rule) = self.parse_qualified_rule() {
                        rules.push(CssRule::Style(style_rule));
                    }
                }
            }
        }
        rules
    }

    fn parse_at_rule(&mut self) -> Option<AtRule> {
        let Some(CssToken::AtKeyword(name)) = self.consume().cloned() else {
            return None;
        };
        let lower_name = name.to_ascii_lowercase();
        let mut prelude = Vec::new();
        let mut block = None;

        while let Some(tok) = self.peek() {
            match tok {
                CssToken::Semicolon => {
                    self.pos += 1;
                    break;
                }
                CssToken::LeftBrace => {
                    self.pos += 1;
                    let raw_block = self.collect_block_tokens();
                    let parsed_block = match lower_name.as_str() {
                        "media" | "supports" | "layer" => {
                            let mut sub = CssParser {
                                tokens: &raw_block,
                                pos: 0,
                            };
                            AtRuleBlock::Rules(sub.parse_rule_list(false))
                        }
                        "font-face" | "page" => {
                            let mut sub = CssParser {
                                tokens: &raw_block,
                                pos: 0,
                            };
                            AtRuleBlock::Declarations(sub.parse_declaration_list())
                        }
                        _ => AtRuleBlock::Raw(raw_block),
                    };
                    block = Some(parsed_block);
                    break;
                }
                _ => {
                    prelude.push(self.consume().unwrap().clone());
                }
            }
        }

        Some(AtRule {
            name: lower_name,
            prelude: trim_whitespace_tokens(&prelude),
            block,
        })
    }

    fn parse_qualified_rule(&mut self) -> Option<StyleRule> {
        let mut prelude = Vec::new();
        while let Some(tok) = self.peek() {
            match tok {
                CssToken::LeftBrace => {
                    self.pos += 1;
                    let block_tokens = self.collect_block_tokens();
                    let trimmed = trim_whitespace_tokens(&prelude);
                    let Ok(selectors) = parse_selector_list(&trimmed) else {
                        return None;
                    };
                    let mut decl_parser = CssParser {
                        tokens: &block_tokens,
                        pos: 0,
                    };
                    let declarations = decl_parser.parse_declaration_list();
                    return Some(StyleRule {
                        selectors,
                        declarations,
                    });
                }
                _ => prelude.push(self.consume().unwrap().clone()),
            }
        }
        None
    }

    fn collect_block_tokens(&mut self) -> Vec<CssToken> {
        let mut depth = 1usize;
        let mut out = Vec::new();
        while let Some(tok) = self.consume() {
            match tok {
                CssToken::LeftBrace => {
                    depth += 1;
                    out.push(CssToken::LeftBrace);
                }
                CssToken::RightBrace => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    out.push(CssToken::RightBrace);
                }
                other => out.push(other.clone()),
            }
        }
        out
    }

    fn parse_declaration_list(&mut self) -> Vec<Declaration> {
        let mut decls = Vec::new();
        while self.peek().is_some() {
            self.skip_whitespace();
            match self.peek() {
                None => break,
                Some(CssToken::Semicolon) => {
                    self.pos += 1;
                }
                Some(CssToken::AtKeyword(_)) => {
                    self.parse_at_rule();
                }
                Some(CssToken::Ident(_)) => {
                    if let Some(decl) = self.parse_declaration() {
                        decls.push(decl);
                    }
                }
                _ => {
                    self.skip_until_semicolon();
                }
            }
        }
        decls
    }

    fn parse_declaration(&mut self) -> Option<Declaration> {
        let Some(CssToken::Ident(prop)) = self.consume().cloned() else {
            self.skip_until_semicolon();
            return None;
        };
        self.skip_whitespace();
        if !matches!(self.peek(), Some(CssToken::Colon)) {
            self.skip_until_semicolon();
            return None;
        }
        self.pos += 1;

        let mut raw = Vec::new();
        let mut paren_depth = 0usize;
        let mut bracket_depth = 0usize;
        while let Some(tok) = self.peek() {
            match tok {
                CssToken::Semicolon if paren_depth == 0 && bracket_depth == 0 => {
                    self.pos += 1;
                    break;
                }
                CssToken::LeftParen | CssToken::Function(_) => {
                    paren_depth += 1;
                    raw.push(self.consume().unwrap().clone());
                }
                CssToken::RightParen => {
                    paren_depth = paren_depth.saturating_sub(1);
                    raw.push(self.consume().unwrap().clone());
                }
                CssToken::LeftBracket => {
                    bracket_depth += 1;
                    raw.push(self.consume().unwrap().clone());
                }
                CssToken::RightBracket => {
                    bracket_depth = bracket_depth.saturating_sub(1);
                    raw.push(self.consume().unwrap().clone());
                }
                _ => raw.push(self.consume().unwrap().clone()),
            }
        }

        let mut trimmed = trim_whitespace_tokens(&raw);
        let important = strip_important(&mut trimmed);
        if trimmed.is_empty() {
            return None;
        }

        let property = if prop.starts_with("--") {
            prop
        } else {
            prop.to_ascii_lowercase()
        };
        let value = parse_value_tokens(&trimmed);

        Some(Declaration {
            property,
            value,
            raw_tokens: trimmed,
            important,
        })
    }

    fn skip_until_semicolon(&mut self) {
        let mut brace_depth = 0usize;
        while let Some(tok) = self.consume() {
            match tok {
                CssToken::LeftBrace => brace_depth += 1,
                CssToken::RightBrace => {
                    if brace_depth == 0 {
                        break;
                    }
                    brace_depth -= 1;
                }
                CssToken::Semicolon if brace_depth == 0 => break,
                _ => {}
            }
        }
    }
}

fn trim_whitespace_tokens(tokens: &[CssToken]) -> Vec<CssToken> {
    let start = tokens
        .iter()
        .position(|t| !matches!(t, CssToken::Whitespace))
        .unwrap_or(tokens.len());
    let end = tokens
        .iter()
        .rposition(|t| !matches!(t, CssToken::Whitespace))
        .map_or(start, |idx| idx + 1);
    tokens[start..end].to_vec()
}

fn strip_important(tokens: &mut Vec<CssToken>) -> bool {
    let non_ws: Vec<usize> = tokens
        .iter()
        .enumerate()
        .filter_map(|(i, t)| (!matches!(t, CssToken::Whitespace)).then_some(i))
        .collect();
    if non_ws.len() < 2 {
        return false;
    }
    let last_idx = non_ws[non_ws.len() - 1];
    let bang_idx = non_ws[non_ws.len() - 2];
    let is_important = matches!(
        (&tokens[bang_idx], &tokens[last_idx]),
        (CssToken::Delim('!'), CssToken::Ident(s)) if s.eq_ignore_ascii_case("important")
    );
    if is_important {
        tokens.truncate(bang_idx);
        while matches!(tokens.last(), Some(CssToken::Whitespace)) {
            tokens.pop();
        }
        true
    } else {
        false
    }
}

pub(crate) fn parse_value_tokens(tokens: &[CssToken]) -> CssValue {
    let mut values = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        match &tokens[i] {
            CssToken::Whitespace | CssToken::Comma => {
                i += 1;
            }
            CssToken::Ident(s) => {
                if let Some(color) = Color::from_named(s) {
                    values.push(CssValue::Color(color));
                } else {
                    values.push(CssValue::Keyword(s.to_ascii_lowercase()));
                }
                i += 1;
            }
            CssToken::Hash { value, .. } => {
                if let Some(color) = Color::from_hex(value) {
                    values.push(CssValue::Color(color));
                } else {
                    values.push(CssValue::Raw(vec![tokens[i].clone()]));
                }
                i += 1;
            }
            CssToken::Dimension { value, unit, .. } => {
                if let Some(u) = LengthUnit::parse(unit) {
                    values.push(CssValue::Length(*value, u));
                } else {
                    values.push(CssValue::Raw(vec![tokens[i].clone()]));
                }
                i += 1;
            }
            CssToken::Percentage(v) => {
                values.push(CssValue::Percentage(*v));
                i += 1;
            }
            CssToken::Number { value, .. } => {
                values.push(CssValue::Number(*value));
                i += 1;
            }
            CssToken::String(s) => {
                values.push(CssValue::String(s.clone()));
                i += 1;
            }
            CssToken::Url(u) => {
                values.push(CssValue::Url(u.clone()));
                i += 1;
            }
            CssToken::Function(name) => {
                let mut depth = 1usize;
                let start = i + 1;
                let mut end = start;
                while end < tokens.len() {
                    match &tokens[end] {
                        CssToken::Function(_) | CssToken::LeftParen => depth += 1,
                        CssToken::RightParen => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    end += 1;
                }
                let inner = &tokens[start..end];
                let lower = name.to_ascii_lowercase();
                if matches!(lower.as_str(), "rgb" | "rgba")
                    && let Some(color) = parse_rgb_function(inner)
                {
                    values.push(CssValue::Color(color));
                } else if matches!(lower.as_str(), "hsl" | "hsla")
                    && let Some(color) = parse_hsl_function(inner)
                {
                    values.push(CssValue::Color(color));
                } else {
                    let args = match parse_value_tokens(inner) {
                        CssValue::List(items) => items,
                        single => vec![single],
                    };
                    values.push(CssValue::Function { name: lower, args });
                }
                i = if end < tokens.len() { end + 1 } else { end };
            }
            other => {
                values.push(CssValue::Raw(vec![other.clone()]));
                i += 1;
            }
        }
    }

    match values.len() {
        0 => CssValue::Raw(tokens.to_vec()),
        1 => values.pop().unwrap(),
        _ => CssValue::List(values),
    }
}

fn parse_rgb_function(inner: &[CssToken]) -> Option<Color> {
    let mut channels = Vec::new();
    for tok in inner {
        match tok {
            CssToken::Whitespace | CssToken::Comma | CssToken::Delim('/') => {}
            CssToken::Number { value, .. } => channels.push((*value, false)),
            CssToken::Percentage(p) => channels.push((*p, true)),
            _ => return None,
        }
    }
    if channels.len() != 3 && channels.len() != 4 {
        return None;
    }
    let to_u8 = |(v, is_pct): (f64, bool)| -> u8 {
        let scaled = if is_pct { v * 2.55 } else { v };
        scaled.round().clamp(0.0, 255.0) as u8
    };
    let a = if let Some(&(av, is_pct)) = channels.get(3) {
        let scaled = if is_pct { av * 2.55 } else { av * 255.0 };
        scaled.round().clamp(0.0, 255.0) as u8
    } else {
        255
    };
    Some(Color::rgba(
        to_u8(channels[0]),
        to_u8(channels[1]),
        to_u8(channels[2]),
        a,
    ))
}

fn parse_hsl_function(inner: &[CssToken]) -> Option<Color> {
    let mut args = Vec::new();
    for tok in inner {
        match tok {
            CssToken::Whitespace | CssToken::Comma | CssToken::Delim('/') => {}
            CssToken::Number { value, .. } => args.push((*value, false, "")),
            CssToken::Percentage(p) => args.push((*p, true, "%")),
            CssToken::Dimension { value, unit, .. } => {
                let deg = match unit.to_ascii_lowercase().as_str() {
                    "deg" => *value,
                    "rad" => value.to_degrees(),
                    "turn" => *value * 360.0,
                    "grad" => *value * 0.9,
                    _ => return None,
                };
                args.push((deg, false, "deg"));
            }
            _ => return None,
        }
    }
    if args.len() != 3 && args.len() != 4 {
        return None;
    }
    let h = args[0].0.rem_euclid(360.0) / 360.0;
    let s = (args[1].0 / 100.0).clamp(0.0, 1.0);
    let l = (args[2].0 / 100.0).clamp(0.0, 1.0);
    let a = if let Some(&(av, is_pct, _)) = args.get(3) {
        let scaled = if is_pct { av * 2.55 } else { av * 255.0 };
        scaled.round().clamp(0.0, 255.0) as u8
    } else {
        255
    };

    let (r, g, b) = if s == 0.0 {
        (l, l, l)
    } else {
        let q = if l < 0.5 {
            l * (1.0 + s)
        } else {
            l + s - l * s
        };
        let p = 2.0 * l - q;
        let hue_to_rgb = |t: f64| -> f64 {
            let t = t.rem_euclid(1.0);
            if t < 1.0 / 6.0 {
                p + (q - p) * 6.0 * t
            } else if t < 0.5 {
                q
            } else if t < 2.0 / 3.0 {
                p + (q - p) * (2.0 / 3.0 - t) * 6.0
            } else {
                p
            }
        };
        (
            hue_to_rgb(h + 1.0 / 3.0),
            hue_to_rgb(h),
            hue_to_rgb(h - 1.0 / 3.0),
        )
    };

    Some(Color::rgba(
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
        a,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_html;

    #[test]
    fn parses_stylesheet_with_important_at_rules_and_recovery() {
        let css = r#"
            @import url(base.css);
            body, .card > p {
                color: #112233 !important;
                margin: 10px 2rem;
                broken-decl;
                background-color: rgba(255, 0, 128, 0.5);
            }
            @media (min-width: 800px) {
                .card { width: 50%; }
            }
        "#;
        let sheet = parse_stylesheet(css);
        assert_eq!(sheet.rules.len(), 3);

        let CssRule::At(import_rule) = &sheet.rules[0] else {
            panic!("expected @import");
        };
        assert_eq!(import_rule.name, "import");

        let CssRule::Style(style_rule) = &sheet.rules[1] else {
            panic!("expected style rule");
        };
        assert_eq!(style_rule.selectors.selectors.len(), 2);
        assert_eq!(style_rule.declarations.len(), 3);
        assert_eq!(style_rule.declarations[0].property, "color");
        assert!(style_rule.declarations[0].important);
        assert_eq!(
            style_rule.declarations[0].value,
            CssValue::Color(Color::rgb(0x11, 0x22, 0x33))
        );
        assert_eq!(
            style_rule.declarations[2].value,
            CssValue::Color(Color::rgba(255, 0, 128, 128))
        );
    }

    #[test]
    fn extracts_style_tags_and_inline_attributes_from_dom() {
        let (doc, _) = parse_html(
            r#"<!DOCTYPE html>
            <html>
              <head>
                <style>
                  p.lead { font-size: 18px; color: navy; }
                </style>
              </head>
              <body>
                <p class="lead" style="margin: 4px; color: red !important;">Hello</p>
              </body>
            </html>"#,
        );
        let styles = extract_document_styles(&doc);
        assert_eq!(styles.stylesheets.len(), 1);
        assert_eq!(styles.inline_styles.len(), 1);
        assert_eq!(styles.inline_styles[0].1.len(), 2);
        assert!(styles.inline_styles[0].1[1].important);
    }
}
