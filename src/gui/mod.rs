//! Fenêtre graphique : l'interface QML du dossier `ui`, affichée par Quickshell.
//!
//! La fenêtre lance `hdg-audio bridge`, lui écrit ses demandes et lit l'état à chaque changement. Les
//! deux processus vivent et s'arrêtent ensemble : aucun service ne reste.

mod bridge;

use std::{
    io,
    os::unix::process::CommandExt as _,
    path::PathBuf,
    process::{Command, Stdio},
};

use anyhow::bail;

pub use bridge::serve;

/// Dossier installé par le paquet ; `HDG_AUDIO_UI` le remplace pendant le développement.
const INSTALLED: &str = "/usr/share/hdg-audio/ui";

/// Ouvre la fenêtre, ou la ramène au premier plan. Avec `toggle`, ferme celle qui est ouverte.
pub fn open(toggle: bool) -> anyhow::Result<()> {
    let folder = std::env::var_os("HDG_AUDIO_UI").map_or_else(|| INSTALLED.into(), PathBuf::from);
    if !folder.join("shell.qml").exists() {
        bail!("la fenêtre n'est pas installée dans {}", folder.display());
    }
    let quickshell = || {
        let mut command = Command::new("quickshell");
        command.arg("--path").arg(&folder);
        command
    };
    let missing = |error: io::Error| match error.kind() {
        io::ErrorKind::NotFound => anyhow::anyhow!("quickshell est introuvable"),
        _ => error.into(),
    };
    let running = quickshell()
        .args(["ipc", "call", "window", if toggle { "toggle" } else { "show" }])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(missing)?;
    if running.success() {
        return Ok(());
    }
    let error = quickshell().arg("--no-duplicate").env("HDG_AUDIO_PROGRAM", std::env::current_exe()?).exec();
    // Ne revient qu'en cas d'échec.
    Err(missing(error))
}
