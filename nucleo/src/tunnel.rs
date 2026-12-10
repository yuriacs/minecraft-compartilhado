//! Tunel do playit.gg. O agente oficial do playit roda no Windows em modo
//! portatil: um .exe que fica aberto enquanto o servidor esta no ar e le a
//! chave de um arquivo na pasta do usuario. Nada e instalado no PC.

use crate::java::hidden;
use crate::out::{line, say};
use crate::net;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn secret_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("playit_gg").join("playit.toml")
}

fn secret_backup() -> PathBuf {
    let mut path = secret_path().into_os_string();
    path.push(".antes-do-minecraft-compartilhado");
    PathBuf::from(path)
}

/// O Windows confirma a assinatura digital do arquivo?
fn signature_valid(path: &Path) -> bool {
    let literal = path.to_string_lossy().replace('\'', "''");
    let output = hidden(Command::new("powershell").args([
        "-NoProfile",
        "-Command",
        &format!("(Get-AuthenticodeSignature -LiteralPath '{literal}').Status"),
    ]))
    .stdin(Stdio::null())
    .output();
    output.map(|o| String::from_utf8_lossy(&o.stdout).trim() == "Valid").unwrap_or(false)
}

/// Baixa (uma vez) o agente oficial, da pagina de versoes do playit no GitHub,
/// e confere a assinatura digital do arquivo.
fn agent_exe(runtime: &Path, version: &str) -> Result<PathBuf, String> {
    let folder = runtime.join("playit");
    let exe = folder.join(format!("playit-{version}.exe"));
    if exe.is_file() {
        return Ok(exe);
    }
    say(&t!(
        "Baixando o agente do túnel (playit {version}, só na primeira vez)...",
        "Downloading the tunnel agent (playit {version}, first time only)..."
    ));
    let arch = if cfg!(target_arch = "x86") { "x86" } else { "x86_64" };
    let url = format!("https://github.com/playit-cloud/playit-agent/releases/download/v{version}/playit-windows-{arch}-signed.exe");
    let partial = folder.join(format!("playit-{version}.exe.verificando"));
    net::download(&url, &partial)?;
    if !signature_valid(&partial) {
        let _ = std::fs::remove_file(&partial);
        return Err(t!(
            "O agente do túnel baixado não tem assinatura digital válida. Não vou usá-lo.",
            "The downloaded tunnel agent doesn't have a valid digital signature. I won't use it."
        ));
    }
    std::fs::rename(&partial, &exe).map_err(|e| e.to_string())?;
    if let Ok(entries) = std::fs::read_dir(&folder) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("playit-") && name.ends_with(".exe") && entry.path() != exe {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    Ok(exe)
}

fn server_cannot_be_reached() {
    line(&t!(
        "    O servidor vai abrir, mas quem está fora não consegue entrar.",
        "    The server will open, but people outside can't join."
    ));
}

/// Sobe o tunel. Devolve o processo do agente, ou `None` se nao deu (o
/// servidor continua abrindo; so nao fica acessivel de fora).
pub fn start(runtime: &Path, version: &str, key: &str) -> Option<Child> {
    let exe = match agent_exe(runtime, version) {
        Ok(exe) => exe,
        Err(error) => {
            line(&t!("    Não consegui subir o túnel: {error}", "    Couldn't start the tunnel: {error}"));
            server_cannot_be_reached();
            return None;
        }
    };
    // A chave do grupo vai para o arquivo que o agente le. Se a pessoa ja usa
    // o playit por conta propria, a chave dela e guardada e devolvida no fim.
    let secret = secret_path();
    if let Some(parent) = secret.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if secret.is_file() {
        let current = std::fs::read_to_string(&secret).unwrap_or_default();
        if !current.contains(key) && !secret_backup().exists() {
            let _ = std::fs::rename(&secret, secret_backup());
        }
    }
    if std::fs::write(&secret, format!("secret_key = \"{key}\"\n")).is_err() {
        line(&t!("    Não consegui gravar a chave do túnel.", "    Couldn't write the tunnel key."));
        server_cannot_be_reached();
        return None;
    }

    // a saida do agente vai para um arquivo: e nela que ele diz se a chave foi aceita
    let folder = exe.parent().unwrap_or(runtime).to_path_buf();
    let log = folder.join("agente.log");
    let _ = std::fs::remove_file(&log);
    let child = std::fs::File::create(&log).and_then(|out| {
        let err = out.try_clone()?;
        hidden(Command::new(&exe).arg("--stdout"))
            .current_dir(&folder)
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err)
            .spawn()
    });
    let mut agent = match child {
        Ok(agent) => agent,
        Err(error) => {
            stop(None);
            line(&t!("    Não consegui subir o túnel: {error}", "    Couldn't start the tunnel: {error}"));
            server_cannot_be_reached();
            return None;
        }
    };

    // da uns segundos para o agente falar com o playit e ve o que ele respondeu
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(500));
        if agent.try_wait().ok().flatten().is_some() {
            stop(None);
            line(&t!(
                "    O agente do túnel fechou logo ao abrir. O servidor vai abrir, mas quem está fora não consegue entrar.",
                "    The tunnel agent closed right after starting. The server will open, but people outside can't join."
            ));
            let shown = log.display();
            line(&t!(
                "    Detalhes em {shown}. Se o playit já estiver aberto neste PC, feche-o antes.",
                "    Details in {shown}. If playit is already open on this PC, close it first."
            ));
            return None;
        }
        if std::fs::read_to_string(&log).unwrap_or_default().contains("InvalidAgentKey") {
            stop(Some(agent));
            line(&t!(
                "    O playit recusou a chave do túnel (ela foi apagada ou trocada no site).",
                "    playit rejected the tunnel key (it was deleted or replaced on the site)."
            ));
            line(&t!(
                "    Cole a chave nova em Opções > Conexão por túnel. O servidor vai abrir, mas quem está fora não consegue entrar.",
                "    Paste the new key in Options > Tunnel connection. The server will open, but people outside can't join."
            ));
            return None;
        }
    }
    line(&t!("    Agente do túnel (playit.gg) iniciado.", "    Tunnel agent (playit.gg) started."));
    Some(agent)
}

/// Encerra o agente e tira a chave do grupo da pasta do usuario.
pub fn stop(agent: Option<Child>) {
    if let Some(mut agent) = agent {
        let _ = agent.kill();
        let _ = agent.wait();
    }
    let secret = secret_path();
    let _ = std::fs::remove_file(&secret);
    if secret_backup().exists() {
        let _ = std::fs::rename(secret_backup(), &secret);
    }
}
