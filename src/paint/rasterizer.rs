use std::io;
use std::path::Path;

use crate::css::{Color, Viewport, compute_styles};
use crate::layout::{Rect, build_layout_tree, layout_tree};
use crate::paint::display_list::{DisplayCommand, DisplayList, build_display_list};
use crate::parse_html;

/// Tampon d'image logiciel RGBA8 (4 octets par pixel).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Framebuffer {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

impl Framebuffer {
    /// Alloue un framebuffer rempli avec `clear_color` (blanc opaque par défaut).
    pub fn new(width: usize, height: usize, clear_color: Color) -> Self {
        let mut pixels = vec![0u8; width * height * 4];
        for px in pixels.as_chunks_mut::<4>().0 {
            px[0] = clear_color.r;
            px[1] = clear_color.g;
            px[2] = clear_color.b;
            px[3] = clear_color.a;
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    #[inline]
    pub fn pixel(&self, x: usize, y: usize) -> Color {
        let idx = (y * self.width + x) * 4;
        Color::rgba(
            self.pixels[idx],
            self.pixels[idx + 1],
            self.pixels[idx + 2],
            self.pixels[idx + 3],
        )
    }

    #[inline]
    pub fn blend_pixel(&mut self, x: isize, y: isize, color: Color) {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height || color.a == 0 {
            return;
        }
        let idx = (y as usize * self.width + x as usize) * 4;
        if color.a == 255 {
            self.pixels[idx] = color.r;
            self.pixels[idx + 1] = color.g;
            self.pixels[idx + 2] = color.b;
            self.pixels[idx + 3] = 255;
            return;
        }
        let a = color.a as u32;
        let inv = 255 - a;
        self.pixels[idx] = ((color.r as u32 * a + self.pixels[idx] as u32 * inv) / 255) as u8;
        self.pixels[idx + 1] =
            ((color.g as u32 * a + self.pixels[idx + 1] as u32 * inv) / 255) as u8;
        self.pixels[idx + 2] =
            ((color.b as u32 * a + self.pixels[idx + 2] as u32 * inv) / 255) as u8;
        self.pixels[idx + 3] = 255;
    }

    pub fn fill_rect(&mut self, rect: Rect, color: Color) {
        let x0 = (rect.x.floor() as isize).max(0);
        let y0 = (rect.y.floor() as isize).max(0);
        let x1 = ((rect.x + rect.width).ceil() as isize).min(self.width as isize);
        let y1 = ((rect.y + rect.height).ceil() as isize).min(self.height as isize);
        for y in y0..y1 {
            for x in x0..x1 {
                self.blend_pixel(x, y, color);
            }
        }
    }

    /// Rastérise une `DisplayList` complète dans ce framebuffer.
    pub fn paint(&mut self, list: &DisplayList) {
        for cmd in &list.commands {
            match cmd {
                DisplayCommand::SolidRect { rect, color } => {
                    self.fill_rect(*rect, *color);
                }
                DisplayCommand::Border {
                    rect,
                    color,
                    top,
                    right,
                    bottom,
                    left,
                } => {
                    if *top > 0.0 {
                        self.fill_rect(
                            Rect {
                                x: rect.x,
                                y: rect.y,
                                width: rect.width,
                                height: *top,
                            },
                            *color,
                        );
                    }
                    if *bottom > 0.0 {
                        self.fill_rect(
                            Rect {
                                x: rect.x,
                                y: rect.y + rect.height - *bottom,
                                width: rect.width,
                                height: *bottom,
                            },
                            *color,
                        );
                    }
                    if *left > 0.0 {
                        self.fill_rect(
                            Rect {
                                x: rect.x,
                                y: rect.y,
                                width: *left,
                                height: rect.height,
                            },
                            *color,
                        );
                    }
                    if *right > 0.0 {
                        self.fill_rect(
                            Rect {
                                x: rect.x + rect.width - *right,
                                y: rect.y,
                                width: *right,
                                height: rect.height,
                            },
                            *color,
                        );
                    }
                }
                DisplayCommand::Text {
                    text,
                    x,
                    y,
                    font_size,
                    color,
                } => {
                    self.draw_text(text, *x, *y, *font_size, *color);
                }
            }
        }
    }

    fn draw_text(&mut self, text: &str, x: f64, y: f64, font_size: f64, color: Color) {
        let scale = (font_size / 8.0).max(1.0).round() as isize;
        let advance = (font_size * 0.58).max((6 * scale) as f64);
        let mut cx = x;
        let cy = y.round() as isize + scale;

        for ch in text.chars() {
            if let Some(glyph) = glyph_5x7(ch) {
                for (row, bits) in glyph.iter().enumerate() {
                    for col in 0..5 {
                        if (bits >> (4 - col)) & 1 == 1 {
                            let px = cx.round() as isize + col * scale;
                            let py = cy + row as isize * scale;
                            for dy in 0..scale {
                                for dx in 0..scale {
                                    self.blend_pixel(px + dx, py + dy, color);
                                }
                            }
                        }
                    }
                }
            }
            cx += advance;
        }
    }

    /// Encode le framebuffer au format BMP 24 bits non compressé (zéro dépendance externe).
    pub fn to_bmp_bytes(&self) -> Vec<u8> {
        let row_stride = (self.width * 3).div_ceil(4) * 4;
        let pixel_data_size = row_stride * self.height;
        let file_size = 54 + pixel_data_size;
        let mut out = Vec::with_capacity(file_size);

        // BITMAPFILEHEADER (14 octets)
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&(file_size as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&54u32.to_le_bytes());

        // BITMAPINFOHEADER (40 octets)
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(self.width as i32).to_le_bytes());
        out.extend_from_slice(&(self.height as i32).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(pixel_data_size as u32).to_le_bytes());
        out.extend_from_slice(&2835u32.to_le_bytes());
        out.extend_from_slice(&2835u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());

        let pad = row_stride - self.width * 3;
        for y in (0..self.height).rev() {
            for x in 0..self.width {
                let c = self.pixel(x, y);
                out.push(c.b);
                out.push(c.g);
                out.push(c.r);
            }
            out.extend(std::iter::repeat_n(0, pad));
        }
        out
    }

    /// Sauvegarde le framebuffer dans un fichier `.bmp`.
    pub fn save_bmp(&self, path: impl AsRef<Path>) -> io::Result<()> {
        std::fs::write(path, self.to_bmp_bytes())
    }
}

/// Pipeline complet bout-en-bout : HTML -> DOM -> CSS Cascade -> Layout -> DisplayList -> Framebuffer.
pub fn render_html_to_framebuffer(html: &str, width: usize, height: usize) -> Framebuffer {
    let viewport = Viewport {
        width: width as f64,
        height: height as f64,
    };
    let (doc, _) = parse_html(html);
    let styled = compute_styles(&doc, viewport);
    let mut fb = Framebuffer::new(width, height, Color::rgb(255, 255, 255));
    if let Some(mut layout_root) = build_layout_tree(&doc, &styled) {
        layout_tree(&mut layout_root, viewport);
        let dl = build_display_list(&layout_root);
        fb.paint(&dl);
    }
    fb
}

/// Police bitmap 5x7 minimale intégrée pour le rendu logiciel ASCII sans dépendance.
fn glyph_5x7(ch: char) -> Option<[u8; 7]> {
    let upper = ch.to_ascii_uppercase();
    let bits = match upper {
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0E],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x08],
        ':' => [0x00, 0x04, 0x00, 0x00, 0x00, 0x04, 0x00],
        '-' => [0x00, 0x00, 0x00, 0x0E, 0x00, 0x00, 0x00],
        ' ' => return None,
        _ => [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F],
    };
    Some(bits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_html_css_page_to_framebuffer_and_bmp() {
        let html = r#"<!DOCTYPE html>
        <html>
          <body style="margin: 0; background-color: #ffffff;">
            <div style="width: 100px; height: 60px; background-color: #ff0000; border: 4px solid #0000ff;">
              <p style="color: #ffffff; margin: 10px;">SCARLET</p>
            </div>
          </body>
        </html>"#;

        let fb = render_html_to_framebuffer(html, 120, 80);
        // Bordure bleue en (1, 1)
        assert_eq!(fb.pixel(1, 1), Color::rgb(0, 0, 255));
        // Fond rouge à l'intérieur de la boîte
        assert_eq!(fb.pixel(6, 6), Color::rgb(255, 0, 0));
        // Fond blanc à l'extérieur
        assert_eq!(fb.pixel(115, 75), Color::rgb(255, 255, 255));

        let bmp = fb.to_bmp_bytes();
        assert_eq!(&bmp[..2], b"BM");
        assert!(bmp.len() > 54);
    }
}
