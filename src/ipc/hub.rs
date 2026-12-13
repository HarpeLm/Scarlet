use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};

use crate::css::Color;
use crate::ipc::protocol::{IpcMessage, SharedFramebuffer};
use crate::js::JsRuntime;
use crate::net::{HttpRequest, RequestServer, Url};
use crate::paint::{Framebuffer, render_html_to_framebuffer};
use crate::parse_html;
use crate::sandbox::SandboxPolicy;

/// Handle vers un processus enfant `WebContent` isolé pour une origine donnée.
pub struct WebContentProcess {
    pub origin: String,
    child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
}

impl WebContentProcess {
    pub fn send(&mut self, msg: &IpcMessage) -> io::Result<()> {
        msg.write_to(&mut self.stdin)
    }

    pub fn recv(&mut self) -> io::Result<IpcMessage> {
        IpcMessage::read_from(&mut self.stdout)
    }

    pub fn shutdown(mut self) {
        let _ = self.send(&IpcMessage::Shutdown);
        drop(self.stdin);
        drop(self.stdout);
        for _ in 0..20 {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Boucle principale d'un processus enfant `WebContent` (lit `stdin`, peint en `shm`, répond sur `stdout`).
pub fn run_webcontent_worker(
    shm_dir: &Path,
    width: usize,
    height: usize,
    stdin: &mut impl Read,
    stdout: &mut impl Write,
) -> io::Result<()> {
    let _ = fs::create_dir_all(shm_dir);
    let mut seq = 0usize;

    while let Ok(msg) = IpcMessage::read_from(stdin) {
        match msg {
            IpcMessage::Ping => {
                IpcMessage::Pong.write_to(stdout)?;
            }
            IpcMessage::Shutdown => break,
            IpcMessage::HtmlPayload { html, .. } => {
                seq += 1;
                let (doc, _) = parse_html(&html);
                let mut rt = JsRuntime::new(doc);
                let _ = rt.run_document_scripts();

                let fb = if rt.dom_mutated {
                    // Re-rendu avec les mutations DOM produites par les scripts
                    let viewport = crate::css::Viewport {
                        width: width as f64,
                        height: height as f64,
                    };
                    let styled = crate::css::compute_styles(&rt.document, viewport);
                    let mut fb = Framebuffer::new(width, height, Color::rgb(255, 255, 255));
                    if let Some(mut layout_root) =
                        crate::layout::build_layout_tree(&rt.document, &styled)
                    {
                        crate::layout::layout_tree(&mut layout_root, viewport);
                        let dl = crate::paint::build_display_list(&layout_root);
                        fb.paint(&dl);
                    }
                    fb
                } else {
                    render_html_to_framebuffer(&html, width, height)
                };

                let shm_path = shm_dir.join(format!("frame_{}_{seq}.shm", std::process::id()));
                SharedFramebuffer::write_framebuffer(&shm_path, &fb)?;
                IpcMessage::FrameReady {
                    width: fb.width as u32,
                    height: fb.height as u32,
                    shm_path: shm_path.to_string_lossy().into_owned(),
                }
                .write_to(stdout)?;
            }
            _ => {
                IpcMessage::Error("message IPC non géré par WebContent".to_string())
                    .write_to(stdout)?;
            }
        }
    }
    Ok(())
}

/// Hub central du navigateur (architecture multi-processus à la Ladybird) :
/// isole chaque origine dans son propre processus `WebContent` sandboxé et centralise le réseau dans `RequestServer`.
pub struct BrowserHub {
    pub request_server: RequestServer,
    pub shm_dir: PathBuf,
    processes: HashMap<String, WebContentProcess>,
}

impl BrowserHub {
    pub fn new(shm_dir: impl Into<PathBuf>) -> io::Result<Self> {
        let dir = shm_dir.into();
        fs::create_dir_all(&dir)?;
        Ok(Self {
            request_server: RequestServer::new(),
            shm_dir: dir,
            processes: HashMap::new(),
        })
    }

    /// Lance un processus `WebContent` isolé et sandboxé pour `origin`.
    pub fn spawn_worker(
        &mut self,
        origin: &str,
        program: &Path,
        args: &[&str],
    ) -> Result<(), String> {
        let policy = SandboxPolicy::WebContent {
            shm_dir: self.shm_dir.clone(),
        };
        let mut cmd = policy.command(program, args);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("échec lancement WebContent pour {origin}: {e}"))?;
        let stdin = child.stdin.take().ok_or("stdin manquant")?;
        let stdout = child.stdout.take().ok_or("stdout manquant")?;

        self.processes.insert(
            origin.to_string(),
            WebContentProcess {
                origin: origin.to_string(),
                child,
                stdin,
                stdout,
            },
        );
        Ok(())
    }

    pub fn active_worker_count(&self) -> usize {
        self.processes.len()
    }

    /// Envoie un `HtmlPayload` au worker de `origin` et lit le `Framebuffer` en mémoire partagée.
    /// Si le processus enfant crashe, il est retiré proprement sans impacter le Hub ni les autres origines.
    pub fn render_via_worker(
        &mut self,
        origin: &str,
        url: &str,
        html: &str,
    ) -> Result<Framebuffer, String> {
        let proc = self
            .processes
            .get_mut(origin)
            .ok_or_else(|| format!("aucun worker actif pour {origin}"))?;

        if let Err(e) = proc.send(&IpcMessage::HtmlPayload {
            url: url.to_string(),
            html: html.to_string(),
        }) {
            if let Some(mut dead) = self.processes.remove(origin) {
                let _ = dead.child.wait();
            }
            return Err(format!(
                "worker WebContent crashé à l'envoi ({origin}): {e}"
            ));
        }

        match proc.recv() {
            Ok(IpcMessage::FrameReady {
                width,
                height,
                shm_path,
            }) => SharedFramebuffer::read_framebuffer(&shm_path, width as usize, height as usize)
                .map_err(|e| format!("lecture shm: {e}")),
            Ok(IpcMessage::Error(e)) => Err(e),
            Ok(other) => Err(format!("réponse IPC inattendue: {other:?}")),
            Err(e) => {
                if let Some(mut dead) = self.processes.remove(origin) {
                    let _ = dead.child.wait();
                }
                Err(format!("worker WebContent crashé ({origin}): {e}"))
            }
        }
    }

    /// Récupère une URL via `RequestServer` et la rend via le worker (ou repli local si aucun worker externe).
    pub fn fetch_and_render(
        &mut self,
        url_str: &str,
        width: usize,
        height: usize,
    ) -> Result<(Url, Framebuffer), String> {
        let url = Url::parse(url_str)?;
        let resp = self.request_server.fetch(HttpRequest::get(url.clone()))?;
        let html = resp.body_text();
        let origin = resp.final_url.origin();
        if self.processes.contains_key(&origin) {
            let fb = self.render_via_worker(&origin, &resp.final_url.to_string(), &html)?;
            Ok((resp.final_url, fb))
        } else {
            let fb = render_html_to_framebuffer(&html, width, height);
            Ok((resp.final_url, fb))
        }
    }

    pub fn shutdown_all(&mut self) {
        for (_, proc) in self.processes.drain() {
            proc.shutdown();
        }
    }
}

impl Drop for BrowserHub {
    fn drop(&mut self) {
        self.shutdown_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn worker_renders_html_and_js_to_shared_framebuffer() {
        let shm_dir = std::env::temp_dir().join("scarlet_ipc_worker_test");
        let _ = fs::remove_dir_all(&shm_dir);

        let mut in_buf = Vec::new();
        IpcMessage::HtmlPayload {
            url: "http://example.com".into(),
            html: r#"<!DOCTYPE html><html><body style="margin:0;"><div id="b" style="width:40px;height:40px;background-color:red;"></div><script>document.getElementById("b").setAttribute("style","width:40px;height:40px;background-color:#00ff00;");</script></body></html>"#.into(),
        }
        .write_to(&mut in_buf)
        .unwrap();
        IpcMessage::Shutdown.write_to(&mut in_buf).unwrap();

        let mut out_buf = Vec::new();
        run_webcontent_worker(&shm_dir, 80, 60, &mut Cursor::new(in_buf), &mut out_buf).unwrap();

        let resp = IpcMessage::read_from(&mut Cursor::new(out_buf)).unwrap();
        let IpcMessage::FrameReady {
            width,
            height,
            shm_path,
        } = resp
        else {
            panic!("expected FrameReady");
        };
        let fb = SharedFramebuffer::read_framebuffer(&shm_path, width as usize, height as usize)
            .unwrap();
        assert_eq!(fb.pixel(10, 10), Color::rgb(0, 255, 0));

        let _ = fs::remove_dir_all(&shm_dir);
    }

    #[test]
    fn hub_isolates_process_crash_without_crashing_other_origins() {
        let shm_dir = std::env::temp_dir().join("scarlet_hub_isolation_test");
        let _ = fs::remove_dir_all(&shm_dir);

        let mut hub = BrowserHub::new(&shm_dir).unwrap();
        // Simule un processus enfant qui quitte immédiatement (crash) pour origin A
        hub.spawn_worker("https://crash.test", Path::new("/usr/bin/false"), &[])
            .unwrap();
        // Simule un second processus vivant pour origin B
        hub.spawn_worker("https://alive.test", Path::new("/bin/cat"), &[])
            .unwrap();
        assert_eq!(hub.active_worker_count(), 2);

        let res = hub.render_via_worker("https://crash.test", "https://crash.test/", "<h1>hi</h1>");
        assert!(res.is_err());
        // L'origine crashée a été nettoyée, l'autre origine reste active
        assert_eq!(hub.active_worker_count(), 1);

        let _ = fs::remove_dir_all(&shm_dir);
    }
}
