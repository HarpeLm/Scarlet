use std::borrow::Cow;

/// Flux d'entrée UTF-8 normalisé et streamable selon la spécification WHATWG HTML5.
///
/// Emprunte directement `&'a str` sans copie ni allocation lorsque l'entrée ne contient
/// aucun `\r` (`Cow::Borrowed`), et utilise NEON (16 octets/cycle sur ARM64) ou SWAR
/// (8 octets/cycle) pour scanner les blocs ASCII.
pub struct InputStream<'a> {
    buf: Cow<'a, str>,
    pos: usize,
    pub line: usize,
    pub col: usize,
    last_char_len: usize,
    prev_line: usize,
    prev_col: usize,
    last_was_eof: bool,
    pending_cr: bool,
    finished: bool,
}

impl<'a> InputStream<'a> {
    /// Crée un `InputStream` complet depuis une chaîne UTF-8 (zéro copie si aucun `\r`).
    pub fn new(input: &'a str) -> Self {
        if !input.as_bytes().contains(&b'\r') {
            return Self {
                buf: Cow::Borrowed(input),
                pos: 0,
                line: 1,
                col: 1,
                last_char_len: 0,
                prev_line: 1,
                prev_col: 1,
                last_was_eof: false,
                pending_cr: false,
                finished: true,
            };
        }
        let mut s = Self::new_owned();
        s.push_str(input);
        s.finish();
        s
    }

    fn new_owned() -> Self {
        Self {
            buf: Cow::Owned(String::new()),
            pos: 0,
            line: 1,
            col: 1,
            last_char_len: 0,
            prev_line: 1,
            prev_col: 1,
            last_was_eof: false,
            pending_cr: false,
            finished: false,
        }
    }

    /// Retourne la tranche interne complète.
    #[inline]
    pub fn as_str(&self) -> &str {
        &self.buf
    }
}

impl InputStream<'static> {
    /// Crée un `InputStream` prêt à recevoir des chunks via `push_str`.
    pub fn new_streaming() -> Self {
        Self::new_owned()
    }

    /// Crée un `InputStream` depuis des octets bruts (remplacement lossy des séquences invalides par `U+FFFD`).
    pub fn from_bytes(bytes: &[u8]) -> Self {
        let text = String::from_utf8_lossy(bytes);
        let mut s = Self::new_owned();
        s.push_str(&text);
        s.finish();
        s
    }
}

impl<'a> InputStream<'a> {
    /// Ajoute un chunk UTF-8 au flux en normalisant `\r\n` et `\r` -> `\n` à la volée.
    pub fn push_str(&mut self, chunk: &str) {
        if chunk.is_empty() {
            return;
        }
        let buf = self.buf.to_mut();
        let bytes = chunk.as_bytes();
        // Fast-path : aucun '\r' dans le chunk et pas de '\r' en attente.
        if !self.pending_cr && !bytes.contains(&b'\r') {
            buf.push_str(chunk);
            return;
        }

        buf.reserve(chunk.len());
        let mut i = 0;
        if self.pending_cr {
            self.pending_cr = false;
            buf.push('\n');
            if bytes[0] == b'\n' {
                i = 1;
            }
        }

        while i < bytes.len() {
            if bytes[i] == b'\r' {
                if i + 1 < bytes.len() {
                    buf.push('\n');
                    i += if bytes[i + 1] == b'\n' { 2 } else { 1 };
                } else {
                    self.pending_cr = true;
                    break;
                }
            } else {
                let start = i;
                while i < bytes.len() && bytes[i] != b'\r' {
                    i += 1;
                }
                buf.push_str(&chunk[start..i]);
            }
        }
    }

    /// Signale la fin du flux (convertit un éventuel `\r` final en `\n`).
    pub fn finish(&mut self) {
        if self.pending_cr {
            self.pending_cr = false;
            self.buf.to_mut().push('\n');
        }
        self.finished = true;
    }

    /// Indique si le flux a reçu `finish()`.
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// Indique s'il reste des données à lire.
    pub fn has_pending_data(&self) -> bool {
        self.pos < self.buf.len()
    }

    /// Retourne le caractère courant sans avancer le curseur.
    #[inline]
    pub fn peek(&self) -> Option<char> {
        let bytes = self.buf.as_bytes();
        let &b = bytes.get(self.pos)?;
        if b < 0x80 {
            Some(b as char)
        } else {
            self.buf[self.pos..].chars().next()
        }
    }

    /// Retourne le caractère à `offset` positions devant le curseur (`0` = courant).
    pub fn peek_n(&self, offset: usize) -> Option<char> {
        let rest = self.buf.get(self.pos..)?;
        if offset == 0 {
            return self.peek();
        }
        rest.chars().nth(offset)
    }

    /// Retourne `true` si les prochains caractères correspondent à `prefix` (insensible à la casse ASCII).
    pub fn starts_with_ascii_insensitive(&self, prefix: &str) -> bool {
        let rest = &self.buf.as_bytes()[self.pos..];
        let p = prefix.as_bytes();
        rest.len() >= p.len() && rest[..p.len()].eq_ignore_ascii_case(p)
    }

    /// Avance le curseur de `count` caractères.
    pub fn advance_by(&mut self, count: usize) {
        for _ in 0..count {
            if self.consume().is_none() {
                break;
            }
        }
    }

    /// Fast-path vectoriel (NEON 16 octets sur ARM64, SWAR 8 octets ailleurs) :
    /// retourne la longueur d'un préfixe ASCII pur sans `<`, `&`, `\0`, `\n`.
    #[inline]
    pub fn scan_plain_ascii_len(&self) -> usize {
        let bytes = &self.buf.as_bytes()[self.pos..];
        let mut i = 0;

        #[cfg(target_arch = "aarch64")]
        {
            // SAFETY: NEON est garanti présent sur tous les CPU aarch64 (Apple Silicon / ARMv8).
            // Les lectures de 16 octets restent strictement dans `i + 16 <= bytes.len()`.
            unsafe {
                use std::arch::aarch64::*;
                let msb_mask = vdupq_n_u8(0x80);
                let lt = vdupq_n_u8(b'<');
                let amp = vdupq_n_u8(b'&');
                let nul = vdupq_n_u8(0);
                let lf = vdupq_n_u8(b'\n');

                while i + 16 <= bytes.len() {
                    let v = vld1q_u8(bytes.as_ptr().add(i));
                    let non_ascii = vtstq_u8(v, msb_mask);
                    let is_lt = vceqq_u8(v, lt);
                    let is_amp = vceqq_u8(v, amp);
                    let is_nul = vceqq_u8(v, nul);
                    let is_lf = vceqq_u8(v, lf);
                    let any = vorrq_u8(
                        vorrq_u8(non_ascii, vorrq_u8(is_lt, is_amp)),
                        vorrq_u8(is_nul, is_lf),
                    );
                    if vmaxvq_u8(any) != 0 {
                        break;
                    }
                    i += 16;
                }
            }
        }

        // Traitement SWAR 8 octets pour la queue (ou architectures non-aarch64).
        while i + 8 <= bytes.len() {
            let chunk = u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
            if (chunk & 0x8080_8080_8080_8080) != 0
                || has_zero_byte(chunk ^ 0x3C3C_3C3C_3C3C_3C3C)
                || has_zero_byte(chunk ^ 0x2626_2626_2626_2626)
                || has_zero_byte(chunk)
                || has_zero_byte(chunk ^ 0x0A0A_0A0A_0A0A_0A0A)
            {
                break;
            }
            i += 8;
        }

        while i < bytes.len() {
            let b = bytes[i];
            if b >= 0x80 || matches!(b, b'<' | b'&' | 0 | b'\n') {
                break;
            }
            i += 1;
        }
        i
    }

    /// Retourne une tranche du buffer interne par offsets d'octets.
    #[inline]
    pub fn slice(&self, start: usize, end: usize) -> &str {
        &self.buf[start..end]
    }

    /// Consomme d'un bloc un run ASCII pur (sans `<`, `&`, `\0`, `\n`, ni non-ASCII)
    /// en retournant la plage d'octets `(start, end)` dans le buffer (zéro allocation).
    #[inline]
    pub fn consume_plain_ascii_run_range(&mut self) -> Option<(usize, usize)> {
        let len = self.scan_plain_ascii_len();
        if len <= 1 {
            return None;
        }
        let start = self.pos;
        self.prev_line = self.line;
        self.prev_col = self.col + len - 1;
        self.pos += len;
        self.col += len;
        self.last_char_len = 1;
        self.last_was_eof = false;
        Some((start, self.pos))
    }

    /// Consomme d'un bloc un run ASCII pur en retournant une tranche empruntée.
    #[inline]
    pub fn consume_plain_ascii_run(&mut self) -> Option<&str> {
        let (start, end) = self.consume_plain_ascii_run_range()?;
        Some(&self.buf[start..end])
    }

    /// Consomme une tranche ASCII contiguë de nom de balise (tout en minuscules).
    #[inline]
    pub fn consume_lowercase_tag_run(&mut self) -> Option<&str> {
        let bytes = &self.buf.as_bytes()[self.pos..];
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if b >= 0x80
                || b.is_ascii_uppercase()
                || matches!(b, b'\t' | b'\n' | 0x0C | b' ' | b'/' | b'>' | 0)
            {
                break;
            }
            i += 1;
        }
        if i <= 1 {
            return None;
        }
        let start = self.pos;
        self.prev_line = self.line;
        self.prev_col = self.col + i - 1;
        self.pos += i;
        self.col += i;
        self.last_char_len = 1;
        self.last_was_eof = false;
        Some(&self.buf[start..self.pos])
    }

    /// Consomme une tranche ASCII contiguë de valeur d'attribut entre guillemets doubles.
    #[inline]
    pub fn consume_attr_dq_run(&mut self) -> Option<&str> {
        let bytes = &self.buf.as_bytes()[self.pos..];
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if b >= 0x80 || matches!(b, b'"' | b'&' | 0 | b'\n') {
                break;
            }
            i += 1;
        }
        if i <= 1 {
            return None;
        }
        let start = self.pos;
        self.prev_line = self.line;
        self.prev_col = self.col + i - 1;
        self.pos += i;
        self.col += i;
        self.last_char_len = 1;
        self.last_was_eof = false;
        Some(&self.buf[start..self.pos])
    }

    /// Consomme et retourne le caractère courant en mettant à jour `(line, col)`.
    #[inline]
    pub fn consume(&mut self) -> Option<char> {
        let bytes = self.buf.as_bytes();
        let Some(&b) = bytes.get(self.pos) else {
            self.last_was_eof = true;
            return None;
        };

        self.last_was_eof = false;
        self.prev_line = self.line;
        self.prev_col = self.col;

        let (c, len) = if b < 0x80 {
            (b as char, 1)
        } else {
            let ch = self.buf[self.pos..].chars().next()?;
            (ch, ch.len_utf8())
        };

        self.pos += len;
        self.last_char_len = len;

        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }

        Some(c)
    }

    /// Recule le curseur d'un caractère et restaure `(line, col)`.
    #[inline]
    pub fn reconsume(&mut self) {
        if self.last_was_eof {
            self.last_was_eof = false;
            return;
        }
        if self.last_char_len > 0 && self.pos >= self.last_char_len {
            self.pos -= self.last_char_len;
            self.last_char_len = 0;
            self.line = self.prev_line;
            self.col = self.prev_col;
        }
    }

    /// Retourne `true` si la fin du flux est atteinte.
    pub fn is_eof(&self) -> bool {
        self.finished && self.pos >= self.buf.len()
    }
}

#[inline]
const fn has_zero_byte(x: u64) -> bool {
    (x.wrapping_sub(0x0101_0101_0101_0101) & !x & 0x8080_8080_8080_8080) != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_flux_basique() {
        let mut stream = InputStream::new("a\r\nb🦀");
        assert_eq!(stream.consume(), Some('a'));
        assert_eq!(stream.line, 1);
        assert_eq!(stream.col, 2);

        assert_eq!(stream.consume(), Some('\n'));
        assert_eq!(stream.line, 2);
        assert_eq!(stream.col, 1);

        assert_eq!(stream.consume(), Some('b'));
        assert_eq!(stream.consume(), Some('🦀'));
        assert_eq!(stream.consume(), None);
    }

    #[test]
    fn test_reconsume_et_peek() {
        let mut stream = InputStream::new("x\ny");
        assert_eq!(stream.peek(), Some('x'));
        assert_eq!(stream.consume(), Some('x'));
        assert_eq!(stream.consume(), Some('\n'));
        assert_eq!(stream.line, 2);
        assert_eq!(stream.col, 1);

        stream.reconsume();
        assert_eq!(stream.line, 1);
        assert_eq!(stream.col, 2);
        assert_eq!(stream.peek(), Some('\n'));
    }

    #[test]
    fn test_ascii_insensitive_prefix() {
        let stream = InputStream::new("DoCtYpE html");
        assert!(stream.starts_with_ascii_insensitive("doctype"));
        assert!(!stream.starts_with_ascii_insensitive("html"));
    }

    #[test]
    fn test_streaming_chunks_cr_lf_et_simd() {
        let mut stream = InputStream::new_streaming();
        stream.push_str("Bonjour tout le monde avec beaucoup de texte ASCII\r");
        stream.push_str("\nSuite<p>");
        stream.finish();

        assert_eq!(stream.scan_plain_ascii_len(), 50);
        let mut collected = String::new();
        while let Some(c) = stream.consume() {
            collected.push(c);
        }
        assert_eq!(
            collected,
            "Bonjour tout le monde avec beaucoup de texte ASCII\nSuite<p>"
        );
    }
}
