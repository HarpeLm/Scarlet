//! Détection d'encodage (BOM + `<meta charset>`) et décodeurs WHATWG sans dépendance externe.

/// Encodages supportés selon la spécification WHATWG Encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Encoding {
    #[default]
    Utf8,
    Utf16Le,
    Utf16Be,
    Windows1252,
    Iso88592,
    Iso885915,
}

impl Encoding {
    /// Résout un label d'encodage WHATWG (insensible à la casse).
    pub fn from_label(label: &str) -> Option<Self> {
        let trimmed = label.trim().to_ascii_lowercase();
        match trimmed.as_str() {
            "utf-8" | "utf8" | "unicode-1-1-utf-8" | "unicode11utf8" | "unicode20utf8"
            | "x-unicode20utf8" => Some(Self::Utf8),
            "utf-16" | "utf-16le" | "utf16le" | "csunicode" | "iso-10646-ucs-2" | "ucs-2"
            | "unicode" | "unicodefeff" => Some(Self::Utf16Le),
            "utf-16be" | "utf16be" | "unicodefffe" => Some(Self::Utf16Be),
            "windows-1252" | "cp1252" | "x-cp1252" | "ansi_x3.4-1968" | "ascii" | "us-ascii"
            | "iso-8859-1" | "iso8859-1" | "iso88591" | "iso_8859-1" | "latin1" | "l1"
            | "csisolatin1" => Some(Self::Windows1252),
            "iso-8859-2" | "iso8859-2" | "iso88592" | "iso_8859-2" | "latin2" | "l2"
            | "csisolatin2" => Some(Self::Iso88592),
            "iso-8859-15" | "iso8859-15" | "iso885915" | "iso_8859-15" | "latin9" | "l9"
            | "csisolatin9" => Some(Self::Iso885915),
            _ => None,
        }
    }
}

/// Détecte le BOM (*Byte Order Mark*) en début de flux et retourne `(Encoding, bom_len)`.
pub fn detect_bom(bytes: &[u8]) -> Option<(Encoding, usize)> {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        Some((Encoding::Utf8, 3))
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        Some((Encoding::Utf16Be, 2))
    } else if bytes.starts_with(&[0xFF, 0xFE]) {
        Some((Encoding::Utf16Le, 2))
    } else {
        None
    }
}

/// Pré-analyse des 1024 premiers octets pour détecter `<meta charset="...">`
/// ou `<meta http-equiv="Content-Type" content="...; charset=...">` (WHATWG §13.2.2.2).
pub fn prescan_meta_charset(bytes: &[u8]) -> Option<Encoding> {
    let limit = bytes.len().min(1024);
    let slice = &bytes[..limit];
    let mut i = 0;

    while i < slice.len() {
        if slice[i] == b'<' {
            // Ignorer les commentaires <!-- ... -->
            if slice[i..].starts_with(b"<!--") {
                i += 4;
                while i + 2 < slice.len() && &slice[i..i + 3] != b"-->" {
                    i += 1;
                }
                i = (i + 3).min(slice.len());
                continue;
            }
            // Vérifier <meta suivi d'un espace ou '/'
            if slice.len() >= i + 6
                && slice[i + 1..i + 5].eq_ignore_ascii_case(b"meta")
                && (slice[i + 5].is_ascii_whitespace() || slice[i + 5] == b'/')
            {
                i += 5;
                let mut got_pragma = false;
                let mut need_pragma: Option<bool> = None;
                let mut charset: Option<Encoding> = None;

                while i < slice.len() && slice[i] != b'>' {
                    while i < slice.len() && (slice[i].is_ascii_whitespace() || slice[i] == b'/') {
                        i += 1;
                    }
                    if i >= slice.len() || slice[i] == b'>' {
                        break;
                    }
                    let name_start = i;
                    while i < slice.len()
                        && !slice[i].is_ascii_whitespace()
                        && slice[i] != b'='
                        && slice[i] != b'>'
                        && slice[i] != b'/'
                    {
                        i += 1;
                    }
                    let attr_name = &slice[name_start..i];
                    while i < slice.len() && slice[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    let mut attr_val: &[u8] = b"";
                    if i < slice.len() && slice[i] == b'=' {
                        i += 1;
                        while i < slice.len() && slice[i].is_ascii_whitespace() {
                            i += 1;
                        }
                        if i < slice.len() && (slice[i] == b'"' || slice[i] == b'\'') {
                            let quote = slice[i];
                            i += 1;
                            let val_start = i;
                            while i < slice.len() && slice[i] != quote {
                                i += 1;
                            }
                            attr_val = &slice[val_start..i];
                            if i < slice.len() && slice[i] == quote {
                                i += 1;
                            }
                        } else {
                            let val_start = i;
                            while i < slice.len()
                                && !slice[i].is_ascii_whitespace()
                                && slice[i] != b'>'
                            {
                                i += 1;
                            }
                            attr_val = &slice[val_start..i];
                        }
                    }

                    if attr_name.eq_ignore_ascii_case(b"http-equiv") {
                        if attr_val.eq_ignore_ascii_case(b"content-type") {
                            got_pragma = true;
                        }
                    } else if attr_name.eq_ignore_ascii_case(b"content") {
                        if let Some(enc) = extract_charset_from_content(attr_val) {
                            charset = Some(enc);
                            if need_pragma.is_none() {
                                need_pragma = Some(true);
                            }
                        }
                    } else if attr_name.eq_ignore_ascii_case(b"charset")
                        && let Ok(s) = std::str::from_utf8(attr_val)
                        && let Some(enc) = Encoding::from_label(s)
                    {
                        charset = Some(enc);
                        need_pragma = Some(false);
                    }
                }

                if let Some(enc) = charset {
                    let valid = match need_pragma {
                        Some(false) => true,
                        Some(true) => got_pragma,
                        None => false,
                    };
                    if valid {
                        return Some(match enc {
                            Encoding::Utf16Le | Encoding::Utf16Be => Encoding::Utf8,
                            other => other,
                        });
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn extract_charset_from_content(val: &[u8]) -> Option<Encoding> {
    let s = std::str::from_utf8(val).ok()?;
    let lower = s.to_ascii_lowercase();
    let idx = lower.find("charset")?;
    let rest = lower[idx + 7..].trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    let raw_label = if let Some(after_q) = rest.strip_prefix('"') {
        after_q.split('"').next()?
    } else if let Some(after_q) = rest.strip_prefix('\'') {
        after_q.split('\'').next()?
    } else {
        rest.split(|c: char| c.is_ascii_whitespace() || c == ';')
            .next()?
    };
    Encoding::from_label(raw_label)
}

/// Décode un buffer d'octets complet en détectant automatiquement BOM puis `<meta charset>`.
pub fn decode_html_bytes(bytes: &[u8]) -> (String, Encoding) {
    if let Some((enc, bom_len)) = detect_bom(bytes) {
        let mut decoder = ByteDecoder::new(enc);
        let mut out = decoder.decode_chunk(&bytes[bom_len..]);
        out.push_str(&decoder.finish());
        return (out, enc);
    }
    let enc = prescan_meta_charset(bytes).unwrap_or(Encoding::Utf8);
    let mut decoder = ByteDecoder::new(enc);
    let mut out = decoder.decode_chunk(bytes);
    out.push_str(&decoder.finish());
    (out, enc)
}

/// Décodeur incrémental par chunks d'octets (gère les caractères coupés entre deux chunks).
pub struct ByteDecoder {
    pub encoding: Encoding,
    pending: Vec<u8>,
}

impl ByteDecoder {
    pub fn new(encoding: Encoding) -> Self {
        Self {
            encoding,
            pending: Vec::new(),
        }
    }

    /// Décode un chunk d'octets en conservant les octets incomplets pour le chunk suivant.
    pub fn decode_chunk(&mut self, chunk: &[u8]) -> String {
        if chunk.is_empty() && self.pending.is_empty() {
            return String::new();
        }
        let mut combined;
        let data: &[u8] = if self.pending.is_empty() {
            chunk
        } else {
            combined = std::mem::take(&mut self.pending);
            combined.extend_from_slice(chunk);
            &combined
        };

        match self.encoding {
            Encoding::Utf8 => self.decode_utf8_chunk(data),
            Encoding::Utf16Le => self.decode_utf16_chunk(data, true),
            Encoding::Utf16Be => self.decode_utf16_chunk(data, false),
            Encoding::Windows1252 => data.iter().map(|&b| decode_windows_1252(b)).collect(),
            Encoding::Iso88592 => data.iter().map(|&b| decode_iso_8859_2(b)).collect(),
            Encoding::Iso885915 => data.iter().map(|&b| decode_iso_8859_15(b)).collect(),
        }
    }

    /// Vide les éventuels octets incomplets en fin de flux (`U+FFFD`).
    pub fn finish(&mut self) -> String {
        if self.pending.is_empty() {
            return String::new();
        }
        let leftover = std::mem::take(&mut self.pending);
        match self.encoding {
            Encoding::Utf8 => String::from_utf8_lossy(&leftover).into_owned(),
            Encoding::Utf16Le | Encoding::Utf16Be => "\u{FFFD}".to_string(),
            _ => String::new(),
        }
    }

    fn decode_utf8_chunk(&mut self, data: &[u8]) -> String {
        // Fast-path: si tout le chunk est ASCII/UTF-8 valide, aucune copie intermédiaire inutile.
        if let Ok(valid) = std::str::from_utf8(data) {
            return valid.to_string();
        }
        let mut out = String::with_capacity(data.len());
        let mut idx = 0;
        while idx < data.len() {
            match std::str::from_utf8(&data[idx..]) {
                Ok(valid) => {
                    out.push_str(valid);
                    break;
                }
                Err(err) => {
                    let valid_up_to = err.valid_up_to();
                    if valid_up_to > 0 {
                        // SAFETY: garanti valide par `valid_up_to`.
                        let valid =
                            unsafe { std::str::from_utf8_unchecked(&data[idx..idx + valid_up_to]) };
                        out.push_str(valid);
                    }
                    idx += valid_up_to;
                    match err.error_len() {
                        Some(bad_len) => {
                            out.push('\u{FFFD}');
                            idx += bad_len;
                        }
                        None => {
                            // Séquence UTF-8 incomplète à la fin du chunk : on la garde pour le suivant.
                            self.pending.extend_from_slice(&data[idx..]);
                            break;
                        }
                    }
                }
            }
        }
        out
    }

    fn decode_utf16_chunk(&mut self, data: &[u8], little_endian: bool) -> String {
        let even_len = data.len() & !1;
        if even_len < data.len() {
            self.pending.push(data[even_len]);
        }
        let mut out = String::with_capacity(even_len / 2);
        let mut i = 0;
        while i < even_len {
            let unit = if little_endian {
                u16::from_le_bytes([data[i], data[i + 1]])
            } else {
                u16::from_be_bytes([data[i], data[i + 1]])
            };
            i += 2;

            if (0xD800..=0xDBFF).contains(&unit) {
                if i + 1 < even_len {
                    let low = if little_endian {
                        u16::from_le_bytes([data[i], data[i + 1]])
                    } else {
                        u16::from_be_bytes([data[i], data[i + 1]])
                    };
                    if (0xDC00..=0xDFFF).contains(&low) {
                        i += 2;
                        let cp = 0x10000 + (((unit as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                        out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                    } else {
                        out.push('\u{FFFD}');
                    }
                } else {
                    // Paire de substitution coupée entre deux chunks : on garde les 2 octets.
                    let rem = if little_endian {
                        unit.to_le_bytes()
                    } else {
                        unit.to_be_bytes()
                    };
                    self.pending.insert(0, rem[1]);
                    self.pending.insert(0, rem[0]);
                    break;
                }
            } else if (0xDC00..=0xDFFF).contains(&unit) {
                out.push('\u{FFFD}');
            } else {
                out.push(char::from_u32(unit as u32).unwrap_or('\u{FFFD}'));
            }
        }
        out
    }
}

fn decode_windows_1252(b: u8) -> char {
    match b {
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
        _ => b as char,
    }
}

fn decode_iso_8859_15(b: u8) -> char {
    match b {
        0xA4 => '\u{20AC}',
        0xA6 => '\u{0160}',
        0xA8 => '\u{0161}',
        0xB4 => '\u{017D}',
        0xB8 => '\u{017E}',
        0xBC => '\u{0152}',
        0xBD => '\u{0153}',
        0xBE => '\u{0178}',
        _ => b as char,
    }
}

fn decode_iso_8859_2(b: u8) -> char {
    if b < 0xA0 {
        return b as char;
    }
    const TABLE: [char; 96] = [
        '\u{00A0}', '\u{0104}', '\u{02D8}', '\u{0141}', '\u{00A4}', '\u{013D}', '\u{015A}',
        '\u{00A7}', '\u{00A8}', '\u{0160}', '\u{015E}', '\u{0164}', '\u{0179}', '\u{00AD}',
        '\u{017D}', '\u{017B}', '\u{00B0}', '\u{0105}', '\u{02DB}', '\u{0142}', '\u{00B4}',
        '\u{013E}', '\u{015B}', '\u{02C7}', '\u{00B8}', '\u{0161}', '\u{015F}', '\u{0165}',
        '\u{017A}', '\u{02DD}', '\u{017E}', '\u{017C}', '\u{0154}', '\u{00C1}', '\u{00C2}',
        '\u{0102}', '\u{00C4}', '\u{0139}', '\u{0106}', '\u{00C7}', '\u{010C}', '\u{00C9}',
        '\u{0118}', '\u{00CB}', '\u{011A}', '\u{00CD}', '\u{00CE}', '\u{010E}', '\u{0110}',
        '\u{0143}', '\u{0147}', '\u{00D3}', '\u{00D4}', '\u{0150}', '\u{00D6}', '\u{00D7}',
        '\u{0158}', '\u{016E}', '\u{00DA}', '\u{0170}', '\u{00DC}', '\u{00DD}', '\u{0162}',
        '\u{00DF}', '\u{0155}', '\u{00E1}', '\u{00E2}', '\u{0103}', '\u{00E4}', '\u{013A}',
        '\u{0107}', '\u{00E7}', '\u{010D}', '\u{00E9}', '\u{0119}', '\u{00EB}', '\u{011B}',
        '\u{00ED}', '\u{00EE}', '\u{010F}', '\u{0111}', '\u{0144}', '\u{0148}', '\u{00F3}',
        '\u{00F4}', '\u{0151}', '\u{00F6}', '\u{00F7}', '\u{0159}', '\u{016F}', '\u{00FA}',
        '\u{0171}', '\u{00FC}', '\u{00FD}', '\u{0163}', '\u{02D9}',
    ];
    TABLE[(b - 0xA0) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bom_detection_et_decodage() {
        let utf8_bom = b"\xEF\xBB\xBF<p>Salut</p>";
        let (text, enc) = decode_html_bytes(utf8_bom);
        assert_eq!(enc, Encoding::Utf8);
        assert_eq!(text, "<p>Salut</p>");

        let utf16le = b"\xFF\xFE<\x00p\x00>\x00\xE9\x00<\x00/\x00p\x00>\x00";
        let (text_le, enc_le) = decode_html_bytes(utf16le);
        assert_eq!(enc_le, Encoding::Utf16Le);
        assert_eq!(text_le, "<p>é</p>");
    }

    #[test]
    fn test_meta_charset_prescan_windows1252() {
        let raw = b"<html><head><meta charset=\"windows-1252\"></head><body>\x80 \x93\xE9\x94</body></html>";
        let (text, enc) = decode_html_bytes(raw);
        assert_eq!(enc, Encoding::Windows1252);
        assert!(text.contains("€ “é”"));
    }

    #[test]
    fn test_streaming_utf8_split_emoji() {
        let emoji = "🦀";
        let bytes = emoji.as_bytes();
        let mut dec = ByteDecoder::new(Encoding::Utf8);
        let p1 = dec.decode_chunk(&bytes[..2]);
        let p2 = dec.decode_chunk(&bytes[2..]);
        let p3 = dec.finish();
        assert_eq!(format!("{p1}{p2}{p3}"), "🦀");
    }
}
