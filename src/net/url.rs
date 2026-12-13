use std::fmt;

/// URL structurée selon WHATWG URL (schéma, hôte, port, chemin, query, fragment).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    pub scheme: String,
    pub host: String,
    pub port: Option<u16>,
    pub path: String,
    pub query: Option<String>,
    pub fragment: Option<String>,
}

impl Url {
    /// Parse une URL absolue (`http://`, `https://`, `file://`).
    pub fn parse(input: &str) -> Result<Self, String> {
        let trimmed = input.trim();
        let (scheme, rest) = trimmed
            .split_once("://")
            .ok_or_else(|| format!("URL invalide (schéma manquant): {trimmed}"))?;
        let scheme = scheme.to_ascii_lowercase();

        let (without_frag, fragment) = match rest.split_once('#') {
            Some((before, frag)) => (before, Some(frag.to_string())),
            None => (rest, None),
        };
        let (without_query, query) = match without_frag.split_once('?') {
            Some((before, q)) => (before, Some(q.to_string())),
            None => (without_frag, None),
        };

        if scheme == "file" {
            return Ok(Self {
                scheme,
                host: String::new(),
                port: None,
                path: without_query.to_string(),
                query,
                fragment,
            });
        }

        let (authority, path) = match without_query.split_once('/') {
            Some((auth, p)) => (auth, format!("/{p}")),
            None => (without_query, "/".to_string()),
        };

        let (host, port) = if let Some((h, p_str)) = authority.rsplit_once(':')
            && !authority.ends_with(']')
        {
            let p = p_str
                .parse::<u16>()
                .map_err(|_| format!("port invalide: {p_str}"))?;
            (h.to_ascii_lowercase(), Some(p))
        } else {
            (authority.to_ascii_lowercase(), None)
        };

        if host.is_empty() {
            return Err("hôte manquant dans l'URL".to_string());
        }

        Ok(Self {
            scheme,
            host,
            port,
            path,
            query,
            fragment,
        })
    }

    pub fn effective_port(&self) -> u16 {
        self.port.unwrap_or(match self.scheme.as_str() {
            "https" => 443,
            "http" => 80,
            _ => 0,
        })
    }

    pub fn origin(&self) -> String {
        if self.scheme == "file" {
            return "file://".to_string();
        }
        match self.port {
            Some(p) => format!("{}://{}:{p}", self.scheme, self.host),
            None => format!("{}://{}", self.scheme, self.host),
        }
    }

    pub fn request_target(&self) -> String {
        match &self.query {
            Some(q) => format!("{}?{q}", self.path),
            None => self.path.clone(),
        }
    }

    /// Résout une URL relative ou absolue par rapport à `self`.
    pub fn resolve(&self, reference: &str) -> Result<Self, String> {
        let r = reference.trim();
        if r.contains("://") {
            return Self::parse(r);
        }
        if let Some(after_slashes) = r.strip_prefix("//") {
            return Self::parse(&format!("{}:{after_slashes}", self.scheme));
        }
        if r.starts_with('/') {
            let mut base = self.origin();
            base.push_str(r);
            return Self::parse(&base);
        }
        let dir = match self.path.rfind('/') {
            Some(idx) => &self.path[..=idx],
            None => "/",
        };
        let mut base = self.origin();
        base.push_str(dir);
        base.push_str(r);
        Self::parse(&base)
    }
}

impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.origin())?;
        write!(f, "{}", self.path)?;
        if let Some(q) = &self.query {
            write!(f, "?{q}")?;
        }
        if let Some(frag) = &self.fragment {
            write!(f, "#{frag}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_resolves_urls() {
        let u = Url::parse("HTTP://Example.COM:8080/docs/index.html?lang=fr#top").unwrap();
        assert_eq!(u.scheme, "http");
        assert_eq!(u.host, "example.com");
        assert_eq!(u.effective_port(), 8080);
        assert_eq!(u.origin(), "http://example.com:8080");
        assert_eq!(u.request_target(), "/docs/index.html?lang=fr");

        let rel = u.resolve("style.css").unwrap();
        assert_eq!(rel.to_string(), "http://example.com:8080/docs/style.css");

        let abs_path = u.resolve("/api/v1").unwrap();
        assert_eq!(abs_path.to_string(), "http://example.com:8080/api/v1");
    }
}
