//! Estado salvo em `~/.config/muralmuretas/config.toml` (respeita `$XDG_CONFIG_HOME`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fence::Fence;

#[derive(Default, Serialize, Deserialize)]
pub struct Config {
    /// Cada cerca vira uma tabela `[[fence]]` no TOML.
    #[serde(default, rename = "fence")]
    pub fences: Vec<Fence>,
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(base.join("muralmuretas").join("config.toml"))
    }

    /// Arquivo ausente: começa vazio. Inválido: renomeia para
    /// `config.toml.invalido` (para não perder nada) e começa vazio.
    pub fn load(path: &Path) -> Self {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Self::default(),
            Err(e) => {
                eprintln!("muralmuretas: não consegui ler {}: {e}", path.display());
                return Self::default();
            }
        };
        match toml::from_str(&text) {
            Ok(config) => config,
            Err(e) => {
                let backup = path.with_extension("toml.invalido");
                eprintln!("muralmuretas: config inválida, movida para {}:\n{e}", backup.display());
                let _ = fs::rename(path, &backup);
                Self::default()
            }
        }
    }

    /// Gravação atômica: escreve num `.tmp` e renomeia por cima.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(self).map_err(io::Error::other)?;
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, text)?;
        fs::rename(&tmp, path)
    }
}
