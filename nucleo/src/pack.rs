//! Modpacks. Dois formatos sao aceitos:
//! - "Server Pack" (.zip), como os do CurseForge: um zip com a pasta mods e as
//!   configuracoes do servidor. Nao tem formato padrao, entao o tipo e a
//!   versao sao deduzidos do que houver dentro e a pessoa confere;
//! - .mrpack do Modrinth: traz um indice com o endereco e o hash de cada mod,
//!   que e baixado direto do Modrinth.

use crate::out::line;
use crate::{java, net};
use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use std::io::Read;
use std::path::Path;

#[derive(Serialize, Debug, Default)]
pub struct PackInfo {
    pub formato: String,
    pub nome: String,
    pub tipo: String,
    pub mc: String,
    pub loader: String,
    pub mods: usize,
    pub raiz: String,
    pub mb: u64,
}

/// So aceita caminhos relativos que fiquem dentro da pasta de destino.
pub fn is_safe_relative(path: &str) -> bool {
    let clean = path.replace('\\', "/");
    if clean.is_empty() || clean.starts_with('/') || Regex::new(r"^[A-Za-z]:").unwrap().is_match(&clean) {
        return false;
    }
    !clean.split('/').any(|part| part == "..")
}

/// O que nao vem de um Server Pack: o que cada PC instala por conta propria e
/// o que e do grupo (mundo, propriedades, licenca).
fn entry_wanted(relative: &str) -> bool {
    let lower = relative.to_lowercase();
    if Regex::new(r"^(libraries|logs|crash-reports|world|\.git)(/|$)").unwrap().is_match(&lower) {
        return false;
    }
    if !lower.contains('/') {
        if Regex::new(r"\.(jar|bat|sh|ps1|cmd|command|log|exe)$").unwrap().is_match(&lower) {
            return false;
        }
        let own = [
            "eula.txt", "server.properties", "user_jvm_args.txt", "variables.txt", "ops.json",
            "whitelist.json", "banned-ips.json", "banned-players.json", "usercache.json",
        ];
        if own.contains(&lower.as_str()) {
            return false;
        }
    }
    true
}

fn open(path: &Path) -> Result<zip::ZipArchive<std::fs::File>, String> {
    let file = std::fs::File::open(path).map_err(|_| t!("Não achei esse arquivo.", "Couldn't find that file."))?;
    zip::ZipArchive::new(file).map_err(|e| e.to_string())
}

fn read_entry(archive: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<String> {
    let mut entry = archive.by_name(name).ok()?;
    let mut text = String::new();
    entry.read_to_string(&mut text).ok()?;
    Some(text)
}

/// Abre o modpack e descreve o que achou, sem alterar nada.
pub fn info(path: &Path) -> Result<PackInfo, String> {
    let mut archive = open(path)?;
    let mut info = PackInfo {
        formato: "desconhecido".into(),
        nome: path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
        mb: std::fs::metadata(path).map(|m| (m.len() as f64 / 1_048_576.0).round() as u64).unwrap_or(0),
        ..Default::default()
    };
    let names: Vec<String> = archive.file_names().map(|n| n.replace('\\', "/")).collect();

    if let Some(text) = read_entry(&mut archive, "modrinth.index.json") {
        let data: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        info.formato = "mrpack".into();
        if let Some(name) = data["name"].as_str() {
            info.nome = name.to_string();
        }
        info.mc = data["dependencies"]["minecraft"].as_str().unwrap_or("").to_string();
        for (key, kind) in [("fabric-loader", "fabric"), ("neoforge", "neoforge"), ("forge", "forge"), ("quilt-loader", "quilt")] {
            if let Some(value) = data["dependencies"][key].as_str() {
                info.tipo = kind.into();
                info.loader = value.to_string();
            }
        }
        info.mods = data["files"]
            .as_array()
            .map(|files| {
                files
                    .iter()
                    .filter(|f| f["path"].as_str().is_some_and(|p| p.starts_with("mods/")) && f["env"]["server"].as_str() != Some("unsupported"))
                    .count()
            })
            .unwrap_or(0);
        return Ok(info);
    }

    // Server Pack: a raiz e a pasta (talvez nenhuma) onde esta "mods/"
    let mod_jar = Regex::new(r"(^|/)mods/[^/]+\.jar$").unwrap();
    let Some(mod_entry) = names.iter().filter(|n| mod_jar.is_match(n)).min_by_key(|n| n.len()) else {
        if names.iter().any(|n| n == "manifest.json") {
            info.formato = "cliente-curseforge".into();
        }
        return Ok(info);
    };
    let root = mod_entry[..mod_entry.rfind("mods/").unwrap()].to_string();
    info.formato = "servidor".into();
    info.mods = names.iter().filter(|n| n.starts_with(&format!("{root}mods/")) && n.ends_with(".jar")).count();
    info.raiz = root.clone();

    // pistas sobre o carregador de mods e a versao
    let neoforge = Regex::new(r"^neoforge-([\w.+-]+?)-installer\.jar$").unwrap();
    let forge = Regex::new(r"^forge-(\d+(?:\.\d+){1,2})-([\w.+-]+?)(?:-installer|-shim|-universal)?\.jar$").unwrap();
    for file in names.iter().filter_map(|n| n.strip_prefix(&root)).filter(|rest| !rest.contains('/')) {
        if let Some(found) = neoforge.captures(file) {
            info.tipo = "neoforge".into();
            info.loader = found[1].to_string();
        } else if let Some(found) = forge.captures(file) {
            info.tipo = "forge".into();
            info.mc = found[1].to_string();
            info.loader = found[2].to_string();
        } else if file.starts_with("fabric-server") && info.tipo.is_empty() {
            info.tipo = "fabric".into();
        }
    }
    let variables_name = format!("{root}variables.txt");
    let variables = names.iter().position(|n| *n == variables_name).and_then(|i| {
        let mut entry = archive.by_index(i).ok()?;
        let mut text = String::new();
        entry.read_to_string(&mut text).ok()?;
        Some(text)
    });
    if let Some(text) = variables {
        if let Some(found) = Regex::new(r#"(?im)^\s*MINECRAFT_VERSION\s*=\s*"?([\d.]+)"#).unwrap().captures(&text) {
            info.mc = found[1].to_string();
        }
        if let Some(found) = Regex::new(r#"(?im)^\s*MODLOADER\s*=\s*"?(\w+)"#).unwrap().captures(&text) {
            let loader = found[1].to_lowercase();
            if ["fabric", "forge", "neoforge"].contains(&loader.as_str()) {
                info.tipo = loader;
            }
        }
        if let Some(found) = Regex::new(r#"(?im)^\s*MODLOADER_VERSION\s*=\s*"?([\w.+-]+)"#).unwrap().captures(&text) {
            info.loader = found[1].to_string();
        }
    }
    if info.tipo == "neoforge" && info.mc.is_empty() {
        // NeoForge 21.1.x e do Minecraft 1.21.1; 26.3.0.x e do 26.3
        if let Some(found) = Regex::new(r"^(\d+)\.(\d+)\.").unwrap().captures(&info.loader) {
            let major: u32 = found[1].parse().unwrap_or(0);
            if major < 26 {
                let mc = format!("1.{}.{}", &found[1], &found[2]);
                info.mc = mc.strip_suffix(".0").map(String::from).unwrap_or(mc);
            }
        }
    }
    Ok(info)
}

/// Copia o conteudo do modpack para a pasta server. Devolve quantos arquivos pos.
pub fn copy_files(path: &Path, info: &PackInfo, server_dir: &Path) -> Result<usize, String> {
    let mut count = 0;
    // os mods antigos saem todos: misturar dois pacotes quebra o servidor
    if let Ok(entries) = std::fs::read_dir(server_dir.join("mods")) {
        for entry in entries.flatten() {
            if entry.path().extension().is_some_and(|e| e.eq_ignore_ascii_case("jar")) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    let mut archive = open(path)?;
    let prefixes: Vec<String> = if info.formato == "mrpack" {
        let text = read_entry(&mut archive, "modrinth.index.json").unwrap_or_default();
        let data: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let files: Vec<&Value> = data["files"]
            .as_array()
            .map(|list| list.iter().filter(|f| f["env"]["server"].as_str() != Some("unsupported")).collect())
            .unwrap_or_default();
        let allowed = Regex::new(r"^https://(cdn\.modrinth\.com|github\.com|raw\.githubusercontent\.com|gitlab\.com)/").unwrap();
        let total = files.len();
        for (done, file) in files.iter().enumerate() {
            let relative = file["path"].as_str().unwrap_or("");
            if !is_safe_relative(relative) {
                return Err(t!("O modpack tem um caminho inválido: {relative}", "The modpack has an invalid path: {relative}"));
            }
            let url = file["downloads"][0].as_str().unwrap_or("");
            // so os servidores que o formato .mrpack permite
            if !allowed.is_match(url) {
                return Err(t!("O modpack aponta para um endereço não permitido: {url}", "The modpack points to an address that isn't allowed: {url}"));
            }
            let target = server_dir.join(relative);
            net::download(url, &target)?;
            if let Some(expected) = file["hashes"]["sha1"].as_str() {
                if java::file_hash::<sha1::Sha1>(&target)? != expected.to_lowercase() {
                    let _ = std::fs::remove_file(&target);
                    return Err(t!("O arquivo {relative} veio diferente do esperado.", "The file {relative} doesn't match what was expected."));
                }
            }
            count += 1;
            let finished = done + 1;
            if finished % 20 == 0 {
                line(&t!("    {finished} de {total} arquivos baixados...", "    {finished} of {total} files downloaded..."));
            }
        }
        vec!["overrides/".into(), "server-overrides/".into()]
    } else {
        vec![info.raiz.clone()]
    };

    for prefix in &prefixes {
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
            let name = entry.name().replace('\\', "/");
            if name.ends_with('/') {
                continue;
            }
            let Some(relative) = name.strip_prefix(prefix.as_str()) else { continue };
            if relative.is_empty() || !is_safe_relative(relative) {
                continue;
            }
            if info.formato != "mrpack" && !entry_wanted(relative) {
                continue;
            }
            if info.formato == "mrpack" && relative == "modrinth.index.json" {
                continue;
            }
            let target = server_dir.join(relative);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut output = std::fs::File::create(&target).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut output).map_err(|e| e.to_string())?;
            count += 1;
        }
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_paths() {
        assert!(is_safe_relative("mods/a.jar"));
        assert!(is_safe_relative("config/x/y.toml"));
        assert!(!is_safe_relative("../fora.jar"));
        assert!(!is_safe_relative("mods/../../fora.jar"));
        assert!(!is_safe_relative("/abs.jar"));
        assert!(!is_safe_relative("C:/Windows/x"));
        assert!(!is_safe_relative(""));
    }

    #[test]
    fn server_pack_entries() {
        assert!(entry_wanted("mods/a.jar"));
        assert!(entry_wanted("config/a.toml"));
        assert!(!entry_wanted("libraries/x.jar"));
        assert!(!entry_wanted("startserver.bat"));
        assert!(!entry_wanted("server.properties"));
        assert!(!entry_wanted("world/level.dat"));
        assert!(!entry_wanted("neoforge-21.1.95-installer.jar"));
    }
}
