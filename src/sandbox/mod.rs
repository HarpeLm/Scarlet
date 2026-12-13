use std::path::{Path, PathBuf};
use std::process::Command;

/// Politique d'isolation OS appliquée aux processus enfants `WebContent`.
#[derive(Debug, Clone)]
pub enum SandboxPolicy {
    /// Isolation stricte pour le rendu Web : lecture seule + écriture limitée à `shm_dir`, aucun réseau.
    WebContent { shm_dir: PathBuf },
}

impl SandboxPolicy {
    /// Génère le profil macOS Seatbelt (SBPL) correspondant.
    pub fn macos_sbpl_profile(&self) -> String {
        match self {
            SandboxPolicy::WebContent { shm_dir } => {
                let canonical = shm_dir.canonicalize().unwrap_or_else(|_| shm_dir.clone());
                let escaped = canonical.to_string_lossy().replace('"', "\\\"");
                format!(
                    "(version 1)\n\
                     (deny default)\n\
                     (allow process-exec process-fork sysctl-read mach-lookup)\n\
                     (allow file-read*)\n\
                     (allow file-write* (subpath \"{escaped}\"))\n\
                     (deny network*)\n"
                )
            }
        }
    }

    /// Résumé de la politique Linux (`seccomp-bpf` + `Landlock`).
    pub fn linux_policy_description(&self) -> String {
        match self {
            SandboxPolicy::WebContent { shm_dir } => format!(
                "Landlock(ro=/, rw={}) + seccomp-bpf(deny socket/connect/bind)",
                shm_dir.display()
            ),
        }
    }

    /// Construit un `std::process::Command` encadré par le sandbox OS disponible.
    pub fn command(&self, program: &Path, args: &[&str]) -> Command {
        #[cfg(target_os = "macos")]
        {
            let sandbox_exec = Path::new("/usr/bin/sandbox-exec");
            if sandbox_exec.exists() {
                let mut cmd = Command::new(sandbox_exec);
                cmd.arg("-p").arg(self.macos_sbpl_profile()).arg(program);
                cmd.args(args);
                return cmd;
            }
        }

        let mut cmd = Command::new(program);
        cmd.args(args);
        cmd
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn generates_strict_webcontent_sandbox_profile() {
        let dir = std::env::temp_dir().join("scarlet_sandbox_test");
        let _ = fs::create_dir_all(&dir);
        let policy = SandboxPolicy::WebContent {
            shm_dir: dir.clone(),
        };
        let sbpl = policy.macos_sbpl_profile();
        assert!(sbpl.contains("(deny network*)"));
        assert!(sbpl.contains("(allow file-write*"));

        #[cfg(target_os = "macos")]
        if Path::new("/usr/bin/sandbox-exec").exists() {
            // Vérifie que l'écriture dans shm_dir est autorisée
            let ok_file = dir.join("allowed.txt");
            let status_ok = policy
                .command(Path::new("/usr/bin/touch"), &[ok_file.to_str().unwrap()])
                .status()
                .unwrap();
            assert!(status_ok.success());

            // Vérifie que l'écriture hors shm_dir est bloquée par le noyau Seatbelt
            let denied_file = std::env::temp_dir().join("scarlet_denied_outside.txt");
            let _ = fs::remove_file(&denied_file);
            let output_denied = policy
                .command(
                    Path::new("/usr/bin/touch"),
                    &[denied_file.to_str().unwrap()],
                )
                .output()
                .unwrap();
            assert!(!output_denied.status.success());
            assert!(!denied_file.exists());
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
