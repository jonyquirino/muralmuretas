//! Processos externos: abrir com `xdg-open`, executar a linha `Exec` de um
//! `.desktop`, comandos personalizados e o seletor do zenity.

use std::ffi::OsStr;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;

use crate::item::{Item, Pick, Target};

/// Roda o comando do usuário (`$1`) num `sh` filho e espera Enter no fim,
/// para a saída não sumir quando o terminal fechar.
const TERMINAL_SCRIPT: &str = r#"sh -c "$1"; printf '\n[Pressione Enter para fechar] '; read _"#;

/// Clique no item: abre a pasta/arquivo/URL ou executa o app/comando.
pub fn activate(item: &Item) -> io::Result<()> {
    let info = item.info();
    match &info.target {
        Target::Open(path) => open(path),
        Target::Url(url) => open(url),
        Target::Exec {
            command,
            terminal,
            workdir,
        } => {
            let args = exec_args(command, &info.name, &info.icon, &item.path);
            run(&args, *terminal, workdir.as_deref())
        }
        Target::Shell { command, terminal } => run_shell(command, *terminal),
        Target::Broken => Err(io::Error::new(io::ErrorKind::NotFound, info.tooltip.clone())),
    }
}

/// Abre a pasta onde o item está.
pub fn open_location(item: &Item) -> io::Result<()> {
    if item.is_command() {
        return Err(io::Error::other("comandos personalizados não têm pasta"));
    }
    open(item.path.parent().unwrap_or(Path::new("/")))
}

pub fn open(target: impl AsRef<OsStr>) -> io::Result<()> {
    let mut cmd = Command::new("xdg-open");
    cmd.arg(target);
    spawn(cmd)
}

/// `sh -c <comando>`, na pasta pessoal; opcionalmente num terminal.
pub fn run_shell(command: &str, terminal: bool) -> io::Result<()> {
    let mut cmd = if terminal {
        let mut c = Command::new("x-terminal-emulator");
        c.args(["-e", "sh", "-c", TERMINAL_SCRIPT, "sh", command]);
        c
    } else {
        let mut c = Command::new("sh");
        c.arg("-c").arg(command);
        c
    };
    if let Some(home) = std::env::var_os("HOME") {
        cmd.current_dir(home);
    }
    spawn(cmd)
}

fn run(args: &[String], terminal: bool, workdir: Option<&Path>) -> io::Result<()> {
    let Some((program, rest)) = args.split_first() else {
        return Err(io::Error::other("linha Exec vazia"));
    };
    let mut cmd = if terminal {
        let mut c = Command::new("x-terminal-emulator");
        c.arg("-e").args(args);
        c
    } else {
        let mut c = Command::new(program);
        c.args(rest);
        c
    };
    if let Some(dir) = workdir.filter(|d| d.is_dir()) {
        cmd.current_dir(dir);
    }
    spawn(cmd)
}

/// Inicia sem prender o app: sem stdin/stdout, num grupo de processos próprio
/// (Ctrl+C no terminal do muralmuretas não mata o que foi aberto) e com uma
/// thread esperando o fim para o processo não virar zumbi.
fn spawn(mut cmd: Command) -> io::Result<()> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    let mut child = cmd.spawn()?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Divide a linha `Exec` em argumentos (aspas e `\` como na especificação)
/// e trata os códigos de campo:
/// - `%f %F %u %U` (e os antigos `%d %D %n %N %v %m`) são removidos;
/// - `%i` vira `--icon <ícone>`, `%c` o nome, `%k` o caminho do .desktop;
/// - `%%` vira `%`.
pub fn exec_args(exec: &str, name: &str, icon: &str, desktop_file: &Path) -> Vec<String> {
    let mut args = Vec::new();
    for arg in split_exec(exec) {
        match arg.as_str() {
            "%f" | "%F" | "%u" | "%U" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => {}
            "%i" => {
                if !icon.is_empty() {
                    args.push("--icon".to_owned());
                    args.push(icon.to_owned());
                }
            }
            _ => {
                let expanded = expand_codes(&arg, name, desktop_file);
                // mantém um "" explícito, mas descarta o que ficou vazio por causa de um código
                if !expanded.is_empty() || arg.is_empty() {
                    args.push(expanded);
                }
            }
        }
    }
    args
}

/// Códigos no meio de um argumento (ex.: `--file=%f`).
fn expand_codes(arg: &str, name: &str, desktop_file: &Path) -> String {
    let mut out = String::with_capacity(arg.len());
    let mut chars = arg.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('%') => out.push('%'),
            Some('c') => out.push_str(name),
            Some('k') => out.push_str(&desktop_file.to_string_lossy()),
            _ => {} // %f, %U etc.: removidos
        }
    }
    out
}

fn split_exec(exec: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut quoted = false;
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '\\' => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    args.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        args.push(current);
    }
    args
}

/// Abre o seletor do zenity numa thread; os caminhos escolhidos chegam pelo
/// canal (lista vazia se cancelar). Permite escolher vários de uma vez.
pub fn pick_paths(pick: Pick) -> Receiver<Vec<PathBuf>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(run_zenity(pick));
    });
    rx
}

fn run_zenity(pick: Pick) -> Vec<PathBuf> {
    let mut cmd = Command::new("zenity");
    cmd.args(["--file-selection", "--multiple", "--separator=\n"]);
    match pick {
        Pick::Apps => {
            cmd.args([
                "--title=Adicionar atalhos",
                "--filename=/usr/share/applications/",
                "--file-filter=Atalhos de aplicativo (*.desktop) | *.desktop",
                "--file-filter=Todos os arquivos | *",
            ]);
        }
        Pick::Folders => {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/".to_owned());
            cmd.args(["--directory", "--title=Adicionar pastas"]);
            cmd.arg(format!("--filename={home}/"));
        }
    }
    let output = match cmd.stdin(Stdio::null()).stderr(Stdio::null()).output() {
        Ok(output) => output,
        Err(e) => {
            eprintln!("muralmuretas: não consegui abrir o zenity ({e}); instale com: sudo apt install zenity");
            return Vec::new();
        }
    };
    if !output.status.success() {
        return Vec::new(); // cancelado
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .collect()
}
