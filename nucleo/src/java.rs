//! Java e servidores: baixa o Java portatil, o Paper, o Fabric, e instala o
//! NeoForge/Forge pelo instalador oficial.

use crate::out::say;
use crate::{net, sys};
use regex::Regex;
use serde_json::Value;
use sha2::Digest;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const SERVER_TYPES: [&str; 4] = ["paper", "fabric", "neoforge", "forge"];

pub fn type_label(kind: &str) -> &'static str {
    match kind {
        "fabric" => "Fabric",
        "neoforge" => "NeoForge",
        "forge" => "Forge",
        _ => "Paper",
    }
}

/// Esconde a janela preta de console dos programas que abrimos.
pub fn hidden(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

/// Hash SHA-1 ou SHA-256 de um arquivo, em hexadecimal minusculo.
pub fn file_hash<D: Digest>(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut digest = D::new();
    let mut buffer = vec![0u8; 1 << 16];
    loop {
        let read = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    Ok(digest.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Procura um programa nas pastas do PATH.
pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|dir| dir.join(name)).find(|p| p.is_file())
}

/// Versao principal de um java.exe (8, 17, 21, 25...). 0 se nao der para saber.
pub fn java_major(exe: &Path) -> u32 {
    let Ok(output) = hidden(Command::new(exe).arg("-version")).stdin(Stdio::null()).output() else { return 0 };
    let text = format!("{}{}", String::from_utf8_lossy(&output.stderr), String::from_utf8_lossy(&output.stdout));
    let pattern = Regex::new(r#"version "(\d+)(?:\.(\d+))?"#).unwrap();
    let Some(found) = pattern.captures(&text) else { return 0 };
    let major: u32 = found[1].parse().unwrap_or(0);
    if major == 1 {
        // "1.8" = Java 8
        return found.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
    }
    major
}

/// Extrai um .zip numa pasta, recusando caminhos que saiam dela.
pub fn extract_zip(zip_path: &Path, target: &Path) -> Result<(), String> {
    let file = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(relative) = entry.enclosed_name() else { continue };
        let destination = target.join(relative);
        if entry.is_dir() {
            std::fs::create_dir_all(&destination).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut output = std::fs::File::create(&destination).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut output).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Um java.exe na versao exigida. Usa o Java do PC so se for exatamente essa
/// versao (servidores com mods antigos nao rodam em Java mais novo); senao
/// baixa um Java portatil (Eclipse Temurin) para .runtime.
pub fn get_java(required: u32, runtime: &Path) -> Result<PathBuf, String> {
    let portable = runtime.join(format!("java-{required}"));
    if let Some(found) = sys::find_file(&portable, "java.exe") {
        return Ok(found);
    }
    if let Some(system) = which("java.exe") {
        if java_major(&system) == required {
            return Ok(system);
        }
    }
    say(&t!(
        "Java {required} não encontrado. Baixando uma cópia portátil (só na primeira vez)...",
        "Java {required} not found. Downloading a portable copy (first time only)..."
    ));
    let zip = runtime.join(format!("java-{required}.zip"));
    let url = format!("https://api.adoptium.net/v3/binary/latest/{required}/ga/windows/x64/jre/hotspot/normal/eclipse");
    net::download(&url, &zip)?;
    let result = extract_zip(&zip, &portable);
    let _ = std::fs::remove_file(&zip);
    result?;
    sys::find_file(&portable, "java.exe").ok_or_else(|| t!("Não consegui preparar o Java portátil.", "Couldn't set up the portable Java."))
}

/// Arquivo da pasta server que comeca com `prefix` e termina em `.jar`.
fn existing_jar(server_dir: &Path, prefix: &str) -> Option<String> {
    let mut names: Vec<String> = std::fs::read_dir(server_dir)
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with(prefix) && n.ends_with(".jar"))
        .collect();
    names.sort();
    names.into_iter().next()
}

/// Apaga os .jar que comecam com `prefix`, menos o `keep`.
fn remove_other_jars(server_dir: &Path, prefix: &str, keep: &str) {
    let Ok(entries) = std::fs::read_dir(server_dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with(prefix) && name.ends_with(".jar") && name != keep {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// O .jar do Paper na versao pedida, baixando (e conferindo o hash) se faltar.
pub fn paper_jar(version: &str, server_dir: &Path) -> Result<String, String> {
    if let Some(name) = existing_jar(server_dir, &format!("paper-{version}-")) {
        return Ok(name);
    }
    say(&t!("Baixando o Paper {version} (só na primeira vez)...", "Downloading Paper {version} (first time only)..."));
    let build = net::get_json(&format!("https://fill.papermc.io/v3/projects/paper/versions/{version}/builds/latest"), 30)?;
    let download = &build["downloads"]["server:default"];
    let name = download["name"].as_str().ok_or("resposta inesperada da API do Paper")?.to_string();
    let url = download["url"].as_str().ok_or("resposta inesperada da API do Paper")?;
    let expected = download["checksums"]["sha256"].as_str().unwrap_or("").to_lowercase();
    let target = server_dir.join(&name);
    net::download(url, &target)?;
    if file_hash::<sha2::Sha256>(&target)? != expected {
        let _ = std::fs::remove_file(&target);
        return Err(t!("O download do Paper veio corrompido. Tente de novo.", "The Paper download came out corrupted. Try again."));
    }
    remove_other_jars(server_dir, "paper-", &name);
    Ok(name)
}

/// O .jar do servidor Fabric: o "server launcher" oficial, um .jar unico que
/// baixa o servidor da Mojang e carrega os mods da pasta server\mods.
pub fn fabric_jar(version: &str, loader: &str, server_dir: &Path) -> Result<String, String> {
    let prefix = if loader.is_empty() { format!("fabric-server-{version}-") } else { format!("fabric-server-{version}-{loader}.") };
    if let Some(name) = existing_jar(server_dir, &prefix) {
        return Ok(name);
    }
    say(&t!(
        "Baixando o servidor Fabric {version} (só na primeira vez)...",
        "Downloading the Fabric server {version} (first time only)..."
    ));
    let loader = if loader.is_empty() { resolve_loader("fabric", version) } else { loader.to_string() };
    if loader.is_empty() {
        return Err(t!("O Fabric ainda não tem versão para o Minecraft {version}.", "Fabric doesn't have a version for Minecraft {version} yet."));
    }
    let meta = "https://meta.fabricmc.net/v2/versions";
    let installers = net::get_json(&format!("{meta}/installer"), 20)?;
    let installer = installers
        .as_array()
        .and_then(|list| list.iter().find(|i| i["stable"].as_bool() == Some(true)))
        .and_then(|i| i["version"].as_str())
        .ok_or_else(|| t!("Não consegui descobrir a versão do instalador do Fabric.", "Couldn't find out the Fabric installer version."))?
        .to_string();
    let name = format!("fabric-server-{version}-{loader}.jar");
    let target = server_dir.join(&name);
    net::download(&format!("{meta}/loader/{version}/{loader}/{installer}/server/jar"), &target)?;
    if std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0) < 10_000 {
        let _ = std::fs::remove_file(&target);
        return Err(t!("O download do servidor Fabric veio incompleto. Tente de novo.", "The Fabric server download came out incomplete. Try again."));
    }
    remove_other_jars(server_dir, "fabric-server-", &name);
    Ok(name)
}

/// Versao mais recente do carregador de mods para uma versao do Minecraft
/// ("" se nao existir). Ela e gravada no config.json, para todos os hosts do
/// grupo instalarem exatamente a mesma.
pub fn resolve_loader(kind: &str, mc: &str) -> String {
    match kind {
        "fabric" => {
            let Ok(Value::Array(loaders)) = net::get_json(&format!("https://meta.fabricmc.net/v2/versions/loader/{mc}"), 20) else {
                return String::new();
            };
            let stable = loaders.iter().find(|l| l["loader"]["stable"].as_bool() == Some(true)).or(loaders.first());
            stable.and_then(|l| l["loader"]["version"].as_str()).unwrap_or("").to_string()
        }
        "neoforge" => {
            // 1.21.1 -> "21.1.x"; 1.21 -> "21.0.x"; 26.3 -> "26.3.0.x"; 26.1.2 -> "26.1.2.x"
            let old = Regex::new(r"^1\.(\d+)(?:\.(\d+))?$").unwrap();
            let prefix = if let Some(found) = old.captures(mc) {
                format!("{}.{}.", &found[1], found.get(2).map(|m| m.as_str()).unwrap_or("0"))
            } else if mc.split('.').count() == 2 {
                format!("{mc}.0.")
            } else {
                format!("{mc}.")
            };
            let Ok(data) = net::get_json("https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge", 20) else {
                return String::new();
            };
            let matching: Vec<&str> = data["versions"]
                .as_array()
                .map(|list| list.iter().filter_map(|v| v.as_str()).filter(|v| v.starts_with(&prefix)).collect())
                .unwrap_or_default();
            let stable = matching.iter().filter(|v| !v.contains('-')).next_back();
            stable.or(matching.last()).map(|v| v.to_string()).unwrap_or_default()
        }
        "forge" => {
            let Ok(data) = net::get_json("https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json", 20) else {
                return String::new();
            };
            let promos = &data["promos"];
            promos[format!("{mc}-recommended")]
                .as_str()
                .or(promos[format!("{mc}-latest")].as_str())
                .unwrap_or("")
                .to_string()
        }
        _ => String::new(),
    }
}

/// Argumentos para iniciar um servidor Forge/NeoForge ja instalado na pasta
/// server ("" se ainda nao foi instalado).
pub fn modded_args(kind: &str, mc: &str, loader: &str, server_dir: &Path) -> String {
    if kind == "neoforge" {
        let args = format!("libraries/net/neoforged/neoforge/{loader}/win_args.txt");
        return if server_dir.join(&args).is_file() { format!("@{args} nogui") } else { String::new() };
    }
    let full = format!("{mc}-{loader}");
    let args = format!("libraries/net/minecraftforge/forge/{full}/win_args.txt");
    if server_dir.join(&args).is_file() {
        return format!("@{args} nogui");
    }
    for jar in [format!("forge-{full}-shim.jar"), format!("forge-{full}.jar"), format!("forge-{full}-universal.jar")] {
        if server_dir.join(&jar).is_file() {
            return format!("-jar \"{jar}\" nogui");
        }
    }
    String::new()
}

/// Garante o servidor Forge/NeoForge instalado e devolve os argumentos para
/// inicia-lo. A instalacao roda o instalador oficial dentro da pasta server; o
/// que ele baixa (libraries, .jar) fica fora do repositorio: cada PC instala o seu.
pub fn install_modded(kind: &str, mc: &str, loader: &str, java: &Path, runtime: &Path, server_dir: &Path) -> Result<String, String> {
    let label = type_label(kind);
    let loader = if loader.is_empty() { resolve_loader(kind, mc) } else { loader.to_string() };
    if loader.is_empty() {
        return Err(t!("O {label} não tem versão para o Minecraft {mc}.", "{label} doesn't have a version for Minecraft {mc}."));
    }
    let arguments = modded_args(kind, mc, &loader, server_dir);
    if !arguments.is_empty() {
        return Ok(arguments);
    }
    let (name, url) = if kind == "neoforge" {
        let name = format!("neoforge-{loader}-installer.jar");
        let url = format!("https://maven.neoforged.net/releases/net/neoforged/neoforge/{loader}/{name}");
        (name, url)
    } else {
        let name = format!("forge-{mc}-{loader}-installer.jar");
        let url = format!("https://maven.minecraftforge.net/net/minecraftforge/forge/{mc}-{loader}/{name}");
        (name, url)
    };
    let installer = runtime.join("instaladores").join(&name);
    if !installer.is_file() {
        say(&t!("Baixando o instalador do {label} {loader}...", "Downloading the {label} {loader} installer..."));
        net::download(&url, &installer)?;
    }
    say(&t!(
        "Instalando o servidor {label} (só na primeira vez neste PC; leva alguns minutos)...",
        "Installing the {label} server (first time on this PC only; it takes a few minutes)..."
    ));
    // as duas grafias da opcao existem conforme a versao do instalador
    for option in ["--installServer", "--install-server"] {
        let child = hidden(Command::new(java).arg("-jar").arg(&installer).arg(option))
            .current_dir(server_dir)
            .stdin(Stdio::null())
            .spawn();
        if let Ok(mut child) = child {
            let deadline = Instant::now() + Duration::from_secs(20 * 60);
            loop {
                if child.try_wait().ok().flatten().is_some() {
                    break;
                }
                if Instant::now() > deadline {
                    let _ = child.kill();
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        }
        let arguments = modded_args(kind, mc, &loader, server_dir);
        if !arguments.is_empty() {
            return Ok(arguments);
        }
    }
    Err(t!(
        "A instalação do servidor {label} não terminou. Veja as mensagens acima.",
        "The {label} server installation didn't finish. See the messages above."
    ))
}

/// Versao minima do Java que a Mojang exige para uma versao do Minecraft (a
/// informacao vem da API do Paper). `None` se nao der para saber.
pub fn java_minimum(version: &str) -> Option<u32> {
    let info = net::get_json(&format!("https://fill.papermc.io/v3/projects/paper/versions/{version}"), 15).ok()?;
    info["version"]["java"]["version"]["minimum"].as_u64().map(|v| v as u32)
}

/// Opcoes de Java recomendadas pelo Paper para essa versao (melhoram o
/// desempenho do servidor). Vazio se nao der para saber.
pub fn recommended_flags(version: &str) -> Vec<String> {
    let Ok(info) = net::get_json(&format!("https://fill.papermc.io/v3/projects/paper/versions/{version}"), 15) else {
        return Vec::new();
    };
    info["version"]["java"]["flags"]["recommended"]
        .as_array()
        .map(|list| list.iter().filter_map(|f| f.as_str()).filter(|f| f.starts_with("-XX:")).map(String::from).collect())
        .unwrap_or_default()
}
