//! Itens de uma mureta: atalho `.desktop`, pasta, arquivo comum ou comando
//! personalizado. Para atalhos/pastas/arquivos o TOML guarda só o caminho; nome,
//! ícone e comando são lidos do disco na primeira vez que o item aparece.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::path::{Path, PathBuf};

use freedesktop_desktop_entry::{DesktopEntry, get_languages_from_env};
use serde::{Deserialize, Serialize};

/// O que escolher no seletor de "Adicionar".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Apps,
    Folders,
}

/// Dados de um comando personalizado (usado pela janela de edição).
#[derive(Clone, Default)]
pub struct CustomCommand {
    pub name: String,
    pub command: String,
    pub terminal: bool,
    /// Nome no tema ou caminho; vazio = ícone padrão.
    pub icon: String,
}

#[derive(Serialize, Deserialize)]
pub struct Item {
    /// Atalho, pasta ou arquivo. Vazio nos comandos personalizados.
    #[serde(default, skip_serializing_if = "is_empty_path")]
    pub path: PathBuf,
    /// Comando personalizado, executado com `sh -c`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub terminal: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
    #[serde(skip)]
    info: OnceCell<ItemInfo>,
}

/// O que acontece ao clicar no item.
pub enum Target {
    /// Linha `Exec` de um `.desktop`, ainda com os códigos `%U`, `%f`...
    Exec {
        command: String,
        terminal: bool,
        workdir: Option<PathBuf>,
    },
    /// Comando personalizado: `sh -c <command>`.
    Shell { command: String, terminal: bool },
    /// Pasta ou arquivo comum: abre com `xdg-open`.
    Open(PathBuf),
    /// `.desktop` com `Type=Link`: abre a URL com `xdg-open`.
    Url(String),
    /// Caminho sumiu, `.desktop` inválido ou comando vazio.
    Broken,
}

pub struct ItemInfo {
    pub name: String,
    /// Nome do ícone no tema (ex.: "firefox") ou caminho absoluto.
    pub icon: String,
    /// Usado quando `icon` não existe no tema.
    pub fallback_icon: &'static str,
    pub tooltip: String,
    pub target: Target,
}

impl Item {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            command: None,
            name: String::new(),
            terminal: false,
            icon: String::new(),
            info: OnceCell::new(),
        }
    }

    pub fn from_command(c: CustomCommand) -> Self {
        Self {
            path: PathBuf::new(),
            command: Some(c.command),
            name: c.name,
            terminal: c.terminal,
            icon: c.icon,
            info: OnceCell::new(),
        }
    }

    pub fn is_command(&self) -> bool {
        self.command.is_some()
    }

    /// Dados do comando, se este item for um comando personalizado.
    pub fn custom(&self) -> Option<CustomCommand> {
        Some(CustomCommand {
            name: self.name.clone(),
            command: self.command.clone()?,
            terminal: self.terminal,
            icon: self.icon.clone(),
        })
    }

    /// Troca o comando (e descarta nome/ícone já resolvidos).
    pub fn set_command(&mut self, c: CustomCommand) {
        *self = Self::from_command(c);
    }

    pub fn info(&self) -> &ItemInfo {
        self.info.get_or_init(|| match &self.command {
            Some(command) => command_info(&self.name, command, self.terminal, &self.icon),
            None => resolve(&self.path),
        })
    }
}

fn is_empty_path(path: &Path) -> bool {
    path.as_os_str().is_empty()
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn command_info(name: &str, command: &str, terminal: bool, icon: &str) -> ItemInfo {
    let command = command.trim();
    let name = match name.trim() {
        "" => command.lines().next().unwrap_or("Comando").to_owned(),
        n => n.to_owned(),
    };
    let fallback_icon = if terminal { "utilities-terminal" } else { "application-x-executable" };
    let icon = match icon.trim() {
        "" => fallback_icon.to_owned(),
        i => match (i.strip_prefix("~/"), std::env::var_os("HOME")) {
            (Some(rest), Some(home)) => PathBuf::from(home).join(rest).to_string_lossy().into_owned(),
            _ => i.to_owned(),
        },
    };
    let target = if command.is_empty() {
        Target::Broken
    } else {
        Target::Shell {
            command: command.to_owned(),
            terminal,
        }
    };
    let where_ = if terminal { " (no terminal)" } else { "" };
    ItemInfo {
        tooltip: format!("{name}{where_}\n$ {command}"),
        name,
        icon,
        fallback_icon,
        target,
    }
}

fn resolve(path: &Path) -> ItemInfo {
    if path.is_dir() {
        return ItemInfo {
            name: display_name(path),
            icon: folder_icon(path).to_owned(),
            fallback_icon: "folder",
            tooltip: path.display().to_string(),
            target: Target::Open(path.to_owned()),
        };
    }
    if !path.exists() {
        return broken(path, "Não encontrado");
    }
    if is_desktop_file(path) {
        return desktop_entry(path).unwrap_or_else(|| broken(path, "Atalho inválido"));
    }
    ItemInfo {
        name: display_name(path),
        icon: "text-x-generic".to_owned(),
        fallback_icon: "text-x-generic",
        tooltip: path.display().to_string(),
        target: Target::Open(path.to_owned()),
    }
}

fn desktop_entry(path: &Path) -> Option<ItemInfo> {
    let locales = get_languages_from_env();
    let entry = DesktopEntry::from_path(path, Some(&locales[..])).ok()?;

    let name = entry
        .name(&locales[..])
        .map(Cow::into_owned)
        .unwrap_or_else(|| display_name(path));
    let tooltip = match entry.comment(&locales[..]) {
        Some(comment) if !comment.is_empty() => format!("{name}\n{comment}"),
        _ => name.clone(),
    };
    let icon = entry
        .icon()
        .filter(|i| !i.is_empty())
        .unwrap_or("application-x-executable")
        .to_owned();

    let target = match entry.type_() {
        Some("Link") => entry
            .url()
            .map(|url| Target::Url(url.to_owned()))
            .unwrap_or(Target::Broken),
        _ => match entry.exec() {
            Some(command) if !command.trim().is_empty() => Target::Exec {
                command: command.to_owned(),
                terminal: entry.terminal(),
                workdir: entry.path().filter(|p| !p.is_empty()).map(PathBuf::from),
            },
            _ => Target::Broken,
        },
    };

    Some(ItemInfo {
        name,
        icon,
        fallback_icon: "application-x-executable",
        tooltip,
        target,
    })
}

fn broken(path: &Path, why: &str) -> ItemInfo {
    ItemInfo {
        name: display_name(path),
        icon: "image-missing".to_owned(),
        fallback_icon: "dialog-warning",
        tooltip: format!("{why}:\n{}", path.display()),
        target: Target::Broken,
    }
}

fn is_desktop_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "desktop")
}

/// Nome do arquivo (sem ".desktop") ou o caminho inteiro, para "/".
fn display_name(path: &Path) -> String {
    let name = if is_desktop_file(path) {
        path.file_stem()
    } else {
        path.file_name()
    };
    name.map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Ícone próprio para a pasta pessoal e as pastas de ~/.config/user-dirs.dirs.
fn folder_icon(path: &Path) -> &'static str {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return "folder";
    };
    if path == home {
        return "user-home";
    }
    let dirs = std::fs::read_to_string(home.join(".config/user-dirs.dirs")).unwrap_or_default();
    for line in dirs.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value
            .trim()
            .trim_matches('"')
            .replace("$HOME", &home.to_string_lossy());
        if Path::new(&value) != path {
            continue;
        }
        return match key.trim() {
            "XDG_DESKTOP_DIR" => "user-desktop",
            "XDG_DOWNLOAD_DIR" => "folder-download",
            "XDG_DOCUMENTS_DIR" => "folder-documents",
            "XDG_MUSIC_DIR" => "folder-music",
            "XDG_PICTURES_DIR" => "folder-pictures",
            "XDG_VIDEOS_DIR" => "folder-videos",
            "XDG_TEMPLATES_DIR" => "folder-templates",
            "XDG_PUBLICSHARE_DIR" => "folder-publicshare",
            _ => "folder",
        };
    }
    "folder"
}
