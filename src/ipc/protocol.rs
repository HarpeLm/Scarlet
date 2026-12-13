use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use crate::css::Color;
use crate::paint::Framebuffer;

/// Message IPC typé échangé entre UI / Hub / WebContent / RequestServer.
#[derive(Debug, Clone, PartialEq)]
pub enum IpcMessage {
    Navigate {
        url: String,
    },
    HtmlPayload {
        url: String,
        html: String,
    },
    FrameReady {
        width: u32,
        height: u32,
        shm_path: String,
    },
    Click {
        x: f64,
        y: f64,
    },
    Ping,
    Pong,
    Shutdown,
    Error(String),
}

impl IpcMessage {
    /// Sérialise le message en trame binaire `[u32 len][u8 tag][payload]`.
    pub fn write_to(&self, w: &mut impl Write) -> io::Result<()> {
        let mut payload = Vec::new();
        match self {
            IpcMessage::Navigate { url } => {
                payload.push(1);
                write_str(&mut payload, url);
            }
            IpcMessage::HtmlPayload { url, html } => {
                payload.push(2);
                write_str(&mut payload, url);
                write_str(&mut payload, html);
            }
            IpcMessage::FrameReady {
                width,
                height,
                shm_path,
            } => {
                payload.push(3);
                payload.extend_from_slice(&width.to_le_bytes());
                payload.extend_from_slice(&height.to_le_bytes());
                write_str(&mut payload, shm_path);
            }
            IpcMessage::Click { x, y } => {
                payload.push(4);
                payload.extend_from_slice(&x.to_le_bytes());
                payload.extend_from_slice(&y.to_le_bytes());
            }
            IpcMessage::Ping => payload.push(5),
            IpcMessage::Pong => payload.push(6),
            IpcMessage::Shutdown => payload.push(7),
            IpcMessage::Error(msg) => {
                payload.push(8);
                write_str(&mut payload, msg);
            }
        }
        w.write_all(&(payload.len() as u32).to_le_bytes())?;
        w.write_all(&payload)?;
        w.flush()
    }

    /// Lit une trame binaire depuis un flux `Read`.
    pub fn read_from(r: &mut impl Read) -> io::Result<Self> {
        let mut len_buf = [0u8; 4];
        r.read_exact(&mut len_buf)?;
        let len = u32::from_le_bytes(len_buf) as usize;
        if len == 0 || len > 64 * 1024 * 1024 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "taille de trame IPC invalide",
            ));
        }
        let mut buf = vec![0u8; len];
        r.read_exact(&mut buf)?;
        let tag = buf[0];
        let mut cur = &buf[1..];
        match tag {
            1 => Ok(IpcMessage::Navigate {
                url: read_str(&mut cur)?,
            }),
            2 => Ok(IpcMessage::HtmlPayload {
                url: read_str(&mut cur)?,
                html: read_str(&mut cur)?,
            }),
            3 => {
                let width = read_u32(&mut cur)?;
                let height = read_u32(&mut cur)?;
                let shm_path = read_str(&mut cur)?;
                Ok(IpcMessage::FrameReady {
                    width,
                    height,
                    shm_path,
                })
            }
            4 => {
                let x = read_f64(&mut cur)?;
                let y = read_f64(&mut cur)?;
                Ok(IpcMessage::Click { x, y })
            }
            5 => Ok(IpcMessage::Ping),
            6 => Ok(IpcMessage::Pong),
            7 => Ok(IpcMessage::Shutdown),
            8 => Ok(IpcMessage::Error(read_str(&mut cur)?)),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("tag IPC inconnu: {tag}"),
            )),
        }
    }
}

fn write_str(buf: &mut Vec<u8>, s: &str) {
    buf.extend_from_slice(&(s.len() as u32).to_le_bytes());
    buf.extend_from_slice(s.as_bytes());
}

fn read_u32(cur: &mut &[u8]) -> io::Result<u32> {
    if cur.len() < 4 {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "u32 IPC"));
    }
    let val = u32::from_le_bytes([cur[0], cur[1], cur[2], cur[3]]);
    *cur = &cur[4..];
    Ok(val)
}

fn read_f64(cur: &mut &[u8]) -> io::Result<f64> {
    if cur.len() < 8 {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "f64 IPC"));
    }
    let val = f64::from_le_bytes([
        cur[0], cur[1], cur[2], cur[3], cur[4], cur[5], cur[6], cur[7],
    ]);
    *cur = &cur[8..];
    Ok(val)
}

fn read_str(cur: &mut &[u8]) -> io::Result<String> {
    let len = read_u32(cur)? as usize;
    if cur.len() < len {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "str IPC"));
    }
    let s = String::from_utf8(cur[..len].to_vec())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "UTF-8 IPC invalide"))?;
    *cur = &cur[len..];
    Ok(s)
}

/// Tampon de pixels RGBA partagé sur disque (`shm`) entre `WebContent` et `Compositor`.
pub struct SharedFramebuffer {
    pub path: PathBuf,
    pub width: usize,
    pub height: usize,
}

impl SharedFramebuffer {
    pub fn write_framebuffer(path: impl AsRef<Path>, fb: &Framebuffer) -> io::Result<Self> {
        let p = path.as_ref().to_path_buf();
        let mut f = File::create(&p)?;
        f.write_all(&fb.pixels)?;
        f.flush()?;
        Ok(Self {
            path: p,
            width: fb.width,
            height: fb.height,
        })
    }

    pub fn read_framebuffer(
        path: impl AsRef<Path>,
        width: usize,
        height: usize,
    ) -> io::Result<Framebuffer> {
        let pixels = fs::read(path)?;
        let expected = width * height * 4;
        if pixels.len() != expected {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("taille shm attendue {expected}, reçue {}", pixels.len()),
            ));
        }
        let mut fb = Framebuffer::new(width, height, Color::rgb(255, 255, 255));
        fb.pixels = pixels;
        Ok(fb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn roundtrips_ipc_messages() {
        let msgs = vec![
            IpcMessage::Navigate {
                url: "http://example.com".into(),
            },
            IpcMessage::FrameReady {
                width: 800,
                height: 600,
                shm_path: "/tmp/frame.shm".into(),
            },
            IpcMessage::Click { x: 12.5, y: 44.0 },
            IpcMessage::Ping,
            IpcMessage::Pong,
        ];
        let mut buf = Vec::new();
        for m in &msgs {
            m.write_to(&mut buf).unwrap();
        }
        let mut cur = Cursor::new(buf);
        for expected in &msgs {
            let decoded = IpcMessage::read_from(&mut cur).unwrap();
            assert_eq!(&decoded, expected);
        }
    }
}
