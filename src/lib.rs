pub mod dom;
pub mod encoding;
pub mod entities;
pub mod input;
pub mod tokenizer;
pub mod tree_builder;

use dom::{Document, Namespace};
use encoding::{ByteDecoder, Encoding, decode_html_bytes, detect_bom, prescan_meta_charset};
use tokenizer::{ParseError, Token, Tokenizer};
use tree_builder::TreeBuilder;

/// Parse une chaîne HTML5 complète en un arbre DOM (`Document`) et retourne
/// les éventuelles erreurs de syntaxe non bloquantes.
pub fn parse_html(input: &str) -> (Document, Vec<ParseError>) {
    TreeBuilder::parse(input)
}

/// Parse un buffer d'octets brut en détectant automatiquement l'encodage (BOM + `<meta charset>`).
pub fn parse_html_bytes(bytes: &[u8]) -> (Document, Encoding, Vec<ParseError>) {
    let (decoded, enc) = decode_html_bytes(bytes);
    let (doc, errors) = TreeBuilder::parse(&decoded);
    (doc, enc, errors)
}

/// Parse un fragment HTML5 dans un contexte donné (`innerHTML`).
pub fn parse_html_fragment(
    context_tag: &str,
    context_ns: Namespace,
    input: &str,
) -> (Document, Vec<ParseError>) {
    TreeBuilder::parse_fragment(context_tag, context_ns, input)
}

/// Parseur HTML5 incrémental par chunks d'octets avec détection d'encodage intégrée.
pub struct StreamingHtmlParser {
    sniff_buf: Vec<u8>,
    decoder: Option<ByteDecoder>,
    tokenizer: Tokenizer,
    builder: TreeBuilder,
}

impl Default for StreamingHtmlParser {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamingHtmlParser {
    pub fn new() -> Self {
        Self {
            sniff_buf: Vec::new(),
            decoder: None,
            tokenizer: Tokenizer::new_streaming(),
            builder: TreeBuilder::new(),
        }
    }

    /// Alimente le parseur avec un nouveau chunk d'octets (ex. depuis le réseau ou un fichier).
    pub fn feed(&mut self, chunk: &[u8]) {
        if chunk.is_empty() {
            return;
        }
        if self.decoder.is_none() {
            self.sniff_buf.extend_from_slice(chunk);
            if self.sniff_buf.len() >= 1024 || detect_bom(&self.sniff_buf).is_some() {
                self.lock_encoding_and_flush();
            }
            return;
        }
        if let Some(dec) = &mut self.decoder {
            let text = dec.decode_chunk(chunk);
            self.tokenizer.push_str(&text);
            self.drain_tokens();
        }
    }

    /// Termine le flux et retourne `(Document, Encoding, Vec<ParseError>)`.
    pub fn finish(mut self) -> (Document, Encoding, Vec<ParseError>) {
        if self.decoder.is_none() {
            self.lock_encoding_and_flush();
        }
        if let Some(dec) = &mut self.decoder {
            let tail = dec.finish();
            self.tokenizer.push_str(&tail);
        }
        let encoding = self
            .decoder
            .as_ref()
            .map(|d| d.encoding)
            .unwrap_or(Encoding::Utf8);

        self.tokenizer.finish();
        loop {
            self.tokenizer.allow_cdata = self
                .builder
                .adjusted_current_node_ns()
                .is_some_and(|ns| ns != Namespace::Html);
            let token = self.tokenizer.next_token();
            let is_eof = token == Token::EndOfFile;
            self.builder.feed_token(token, &mut self.tokenizer);
            if is_eof {
                break;
            }
        }

        let mut errors = self.tokenizer.errors;
        errors.extend(self.builder.errors);
        (self.builder.document, encoding, errors)
    }

    fn lock_encoding_and_flush(&mut self) {
        let buf = std::mem::take(&mut self.sniff_buf);
        let (enc, start) = if let Some((bom_enc, bom_len)) = detect_bom(&buf) {
            (bom_enc, bom_len)
        } else {
            (prescan_meta_charset(&buf).unwrap_or(Encoding::Utf8), 0)
        };
        let mut dec = ByteDecoder::new(enc);
        let text = dec.decode_chunk(&buf[start..]);
        self.decoder = Some(dec);
        self.tokenizer.push_str(&text);
        self.drain_tokens();
    }

    fn drain_tokens(&mut self) {
        loop {
            self.tokenizer.allow_cdata = self
                .builder
                .adjusted_current_node_ns()
                .is_some_and(|ns| ns != Namespace::Html);
            let Some(token) = self.tokenizer.try_next_token() else {
                break;
            };
            let is_eof = token == Token::EndOfFile;
            self.builder.feed_token(token, &mut self.tokenizer);
            if is_eof {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_streaming_html_parser_chunks_and_encoding() {
        let raw = b"<!DOCTYPE html><html><head><meta charset=\"windows-1252\"><title>Test</title></head><body><p>Prix: 10\x80</p></body></html>";
        let mut parser = StreamingHtmlParser::new();
        for chunk in raw.chunks(7) {
            parser.feed(chunk);
        }
        let (doc, enc, _errors) = parser.finish();
        assert_eq!(enc, Encoding::Windows1252);
        let printed = doc.pretty_print();
        assert!(printed.contains("Prix: 10€"));
    }
}
