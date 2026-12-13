use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use crate::net::url::Url;

/// Requête HTTP construite pour le `RequestServer`.
#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub method: String,
    pub url: Url,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpRequest {
    pub fn get(url: Url) -> Self {
        Self {
            method: "GET".to_string(),
            url,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }
}

/// Réponse HTTP retournée par le `RequestServer`.
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub final_url: Url,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// Vérifie la politique CORS basique pour une origine requérante.
    pub fn allows_cors(&self, request_origin: &str) -> bool {
        if self.final_url.origin() == request_origin {
            return true;
        }
        matches!(
            self.header("access-control-allow-origin"),
            Some("*") | Some(_) if self.header("access-control-allow-origin") == Some("*") || self.header("access-control-allow-origin") == Some(request_origin)
        )
    }
}

/// Serveur de requêtes réseau isolé (`RequestServer`) avec cookies, redirections et cache.
#[derive(Debug, Default)]
pub struct RequestServer {
    cookies: HashMap<String, Vec<(String, String)>>,
    cache: HashMap<String, HttpResponse>,
}

impl RequestServer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Exécute une requête HTTP/1.1 ou `file://` avec gestion des redirections, cookies et cache.
    pub fn fetch(&mut self, req: HttpRequest) -> Result<HttpResponse, String> {
        if req.method == "GET"
            && let Some(cached) = self.cache.get(&req.url.to_string())
        {
            return Ok(cached.clone());
        }

        let mut current_url = req.url.clone();
        let mut method = req.method.clone();
        let mut body = req.body.clone();

        for _ in 0..8 {
            if current_url.scheme == "file" {
                let bytes = fs::read(&current_url.path)
                    .map_err(|e| format!("lecture fichier '{}': {e}", current_url.path))?;
                return Ok(HttpResponse {
                    status: 200,
                    reason: "OK".to_string(),
                    headers: vec![("content-type".to_string(), "text/html".to_string())],
                    body: bytes,
                    final_url: current_url,
                });
            }

            if current_url.scheme != "http" {
                return Err(format!(
                    "schéma '{}' non supporté sans couche TLS externe",
                    current_url.scheme
                ));
            }

            let resp = self.send_http1(&method, &current_url, &req.headers, &body)?;
            self.store_cookies(&current_url.host, &resp.headers);

            if matches!(resp.status, 301 | 302 | 303 | 307 | 308)
                && let Some(loc) = resp.header("location")
            {
                current_url = current_url.resolve(loc)?;
                if resp.status == 303 || (matches!(resp.status, 301 | 302) && method == "POST") {
                    method = "GET".to_string();
                    body.clear();
                }
                continue;
            }

            if method == "GET"
                && resp.status == 200
                && !resp
                    .header("cache-control")
                    .is_some_and(|cc| cc.contains("no-store"))
            {
                self.cache.insert(req.url.to_string(), resp.clone());
            }
            return Ok(resp);
        }

        Err("trop de redirections HTTP".to_string())
    }

    fn send_http1(
        &self,
        method: &str,
        url: &Url,
        extra_headers: &[(String, String)],
        body: &[u8],
    ) -> Result<HttpResponse, String> {
        let addr = format!("{}:{}", url.host, url.effective_port());
        let mut stream =
            TcpStream::connect(&addr).map_err(|e| format!("connexion TCP à {addr}: {e}"))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

        let mut raw_req = format!(
            "{method} {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: Scarlet/0.1\r\nConnection: close\r\n",
            url.request_target(),
            url.host
        );
        if let Some(cookie_hdr) = self.cookie_header(&url.host) {
            raw_req.push_str(&format!("Cookie: {cookie_hdr}\r\n"));
        }
        for (k, v) in extra_headers {
            raw_req.push_str(&format!("{k}: {v}\r\n"));
        }
        if !body.is_empty() {
            raw_req.push_str(&format!("Content-Length: {}\r\n", body.len()));
        }
        raw_req.push_str("\r\n");

        stream
            .write_all(raw_req.as_bytes())
            .map_err(|e| format!("écriture HTTP: {e}"))?;
        if !body.is_empty() {
            stream
                .write_all(body)
                .map_err(|e| format!("écriture corps HTTP: {e}"))?;
        }

        let mut raw_resp = Vec::new();
        stream
            .read_to_end(&mut raw_resp)
            .map_err(|e| format!("lecture réponse HTTP: {e}"))?;

        parse_http_response(&raw_resp, url.clone())
    }

    fn store_cookies(&mut self, host: &str, headers: &[(String, String)]) {
        for (k, v) in headers {
            if k.eq_ignore_ascii_case("set-cookie")
                && let Some(nv) = v.split(';').next()
                && let Some((name, val)) = nv.split_once('=')
            {
                let jar = self.cookies.entry(host.to_string()).or_default();
                let n = name.trim().to_string();
                let value = val.trim().to_string();
                if let Some(existing) = jar.iter_mut().find(|(k, _)| k == &n) {
                    existing.1 = value;
                } else {
                    jar.push((n, value));
                }
            }
        }
    }

    fn cookie_header(&self, host: &str) -> Option<String> {
        let jar = self.cookies.get(host)?;
        if jar.is_empty() {
            return None;
        }
        Some(
            jar.iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("; "),
        )
    }
}

fn parse_http_response(raw: &[u8], final_url: Url) -> Result<HttpResponse, String> {
    let split_pos = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| "réponse HTTP malformée (en-têtes non terminés)".to_string())?;
    let head_str = String::from_utf8_lossy(&raw[..split_pos]);
    let body_raw = &raw[split_pos + 4..];

    let mut lines = head_str.split("\r\n");
    let status_line = lines.next().ok_or("ligne de statut manquante")?;
    let mut parts = status_line.splitn(3, ' ');
    let _version = parts.next();
    let status = parts
        .next()
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| format!("statut HTTP invalide: {status_line}"))?;
    let reason = parts.next().unwrap_or("").to_string();

    let mut headers = Vec::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }

    let is_chunked = headers.iter().any(|(k, v)| {
        k.eq_ignore_ascii_case("transfer-encoding") && v.to_ascii_lowercase().contains("chunked")
    });
    let body = if is_chunked {
        decode_chunked(body_raw)?
    } else {
        body_raw.to_vec()
    };

    Ok(HttpResponse {
        status,
        reason,
        headers,
        body,
        final_url,
    })
}

fn decode_chunked(mut data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    while let Some(crlf) = data.windows(2).position(|w| w == b"\r\n") {
        let size_line = std::str::from_utf8(&data[..crlf])
            .map_err(|_| "taille chunk UTF-8 invalide")?
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        let size = usize::from_str_radix(size_line, 16)
            .map_err(|_| format!("taille chunk hex invalide: {size_line}"))?;
        data = &data[crlf + 2..];
        if size == 0 {
            break;
        }
        if data.len() < size {
            return Err("chunk tronqué".to_string());
        }
        out.extend_from_slice(&data[..size]);
        data = &data[size..];
        if data.starts_with(b"\r\n") {
            data = &data[2..];
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn fetches_http_with_redirect_cookies_and_chunked_body() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();

        let handle = thread::spawn(move || {
            // Requête 1 : redirection 302 + Set-Cookie
            let (mut s1, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = s1.read(&mut buf);
            let resp1 = "HTTP/1.1 302 Found\r\nLocation: /final\r\nSet-Cookie: sid=scarlet42; Path=/\r\nContent-Length: 0\r\n\r\n";
            s1.write_all(resp1.as_bytes()).unwrap();
            drop(s1);

            // Requête 2 : vérifie le Cookie envoyé et répond en chunked + CORS
            let (mut s2, _) = listener.accept().unwrap();
            let mut buf2 = [0u8; 1024];
            let n = s2.read(&mut buf2).unwrap();
            let req2 = String::from_utf8_lossy(&buf2[..n]);
            assert!(req2.contains("Cookie: sid=scarlet42"));
            let resp2 = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nAccess-Control-Allow-Origin: *\r\n\r\n7\r\nScarlet\r\n1\r\n!\r\n0\r\n\r\n";
            s2.write_all(resp2.as_bytes()).unwrap();
            drop(s2);
        });

        let mut server = RequestServer::new();
        let url = Url::parse(&format!("http://127.0.0.1:{port}/start")).unwrap();
        let resp = server.fetch(HttpRequest::get(url)).unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body_text(), "Scarlet!");
        assert!(resp.allows_cors("https://autre-site.fr"));

        handle.join().unwrap();
    }
}
