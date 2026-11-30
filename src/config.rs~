//! Estado salvo em `~/.config/muralmuretas/config.toml` (respeita `$XDG_CONFIG_HOME`)
//! e o atalho de início automático em `~/.config/autostart/muralmuretas.desktop`.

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

/// `$XDG_CONFIG_HOME` (se for absoluto) ou `~/.config`.
pub fn config_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        Some(config_dir()?.join("muralmuretas").join("config.toml"))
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

// ---------------------------------------------------------------------------
// Iniciar com o sistema
// ---------------------------------------------------------------------------

fn autostart_path() -> Option<PathBuf> {
    Some(config_dir()?.join("autostart").join("muralmuretas.desktop"))
}

/// O atalho existe e não foi desativado (pelo "Aplicativos de inicialização"
/// do Cinnamon, que grava `X-GNOME-Autostart-enabled=false`, ou `Hidden=true`).
pub fn autostart_enabled() -> bool {
    let Some(text) = autostart_path().and_then(|p| fs::read_to_string(p).ok()) else {
        return false;
    };
    !text.lines().any(|line| {
        let line: String = line.chars().filter(|c| !c.is_whitespace()).collect();
        line == "Hidden=true" || line == "X-GNOME-Autostart-enabled=false"
    })
}

pub fn set_autostart(enable: bool) -> io::Result<()> {
    let path = autostart_path().ok_or_else(|| io::Error::other("HOME não definido"))?;
    if !enable {
        return match fs::remove_file(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        };
    }
    let exec = exec_quote(&executable_path()?);
    let text = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Mural Muretas\n\
         Comment=Muretas para organizar atalhos e pastas no desktop\n\
         Exec={exec}\n\
         Icon=user-desktop\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n\
         X-GNOME-Autostart-Delay=5\n"
    );
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(&path, text)
}

/// AppImage: `$APPIMAGE` aponta para o arquivo .AppImage (o executável real
/// fica num ponto de montagem temporário). Fora dele: o próprio executável.
fn executable_path() -> io::Result<PathBuf> {
    if let Ok(appimage) = std::env::var("APPIMAGE") {
        if !appimage.is_empty() {
            return Ok(PathBuf::from(appimage));
        }
    }
    let exe = std::env::current_exe()?;
    // Recompilado com o app aberto: o Linux devolve "…/muralmuretas (deleted)".
    let fixed = exe
        .to_str()
        .and_then(|s| s.strip_suffix(" (deleted)"))
        .map(PathBuf::from);
    Ok(fixed.unwrap_or(exe))
}

/// Caminho no formato da chave `Exec`: entre aspas se tiver caracteres
/// especiais, com `\` escapado para a chave e `%` dobrado.
fn exec_quote(path: &Path) -> String {
    let text = path.to_string_lossy();
    let safe = text
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-+,".contains(c));
    let quoted = if safe {
        text.into_owned()
    } else {
        let mut out = String::from("\"");
        for c in text.chars() {
            if matches!(c, '"' | '`' | '$' | '\\') {
                out.push('\\');
            }
            out.push(c);
        }
        out.push('"');
        out
    };
    quoted.replace('\\', "\\\\").replace('%', "%%")
}

// ---------------------------------------------------------------------------
// Cores no TOML
// ---------------------------------------------------------------------------

/// `Color32` <-> "#RRGGBBAA" (sem pré-multiplicar, fácil de editar à mão).
/// Também aceita "#RRGGBB" (opaco). Usado pelas muretas e pelas notas.
pub mod hex_color {
    use eframe::egui::Color32;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(color: &Color32, s: S) -> Result<S::Ok, S::Error> {
        let [r, g, b, a] = color.to_srgba_unmultiplied();
        s.serialize_str(&format!("#{r:02x}{g:02x}{b:02x}{a:02x}"))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Color32, D::Error> {
        let text = String::deserialize(d)?;
        parse(&text).ok_or_else(|| {
            serde::de::Error::custom(format!(
                "cor inválida \"{text}\" (use #RRGGBB ou #RRGGBBAA)"
            ))
        })
    }

    fn parse(text: &str) -> Option<Color32> {
        let hex = text.trim().strip_prefix('#')?;
        let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
        let (r, g, b) = (byte(0)?, byte(2)?, byte(4)?);
        let a = match hex.len() {
            6 => 255,
            8 => byte(6)?,
            _ => return None,
        };
        Some(Color32::from_rgba_unmultiplied(r, g, b, a))
    }
}
