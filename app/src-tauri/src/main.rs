//! Janela do Minecraft Compartilhado (Tauri).
//!
//! Este lado do programa nao faz o trabalho do servidor: quem faz e o nucleo
//! (mcc.exe), o mesmo que a janela antiga usava. Aqui so:
//! - abrimos o nucleo com os comandos que a janela pede e repassamos cada linha
//!   que ele escreve (evento "nucleo");
//! - mandamos para ele as respostas e os comandos do servidor;
//! - cuidamos do que e deste PC: configuracao inicial do grupo, ajustes locais,
//!   arquivos de plugins/mods e escolha de arquivos.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// O nucleo que esta rodando agora (um de cada vez, como na janela antiga).
#[derive(Default)]
struct Core {
    stdin: Mutex<Option<ChildStdin>>,
    running: Mutex<bool>,
}

fn hidden(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn data_dir() -> PathBuf {
    // MC_DADOS: pasta de configuracao separada, para testes
    if let Some(dir) = std::env::var_os("MC_DADOS") {
        return PathBuf::from(dir);
    }
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")).join("MinecraftCompartilhado")
}

fn read_json(path: &Path) -> Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok())
        .unwrap_or(Value::Null)
}

/// Pasta do servidor do grupo neste PC (configurada na primeira vez).
fn group_folder() -> Option<PathBuf> {
    let saved = read_json(&data_dir().join("grupo.json"));
    let folder = PathBuf::from(saved["pasta"].as_str()?);
    folder.join(".git").exists().then_some(folder)
}

/// O nucleo fica ao lado deste programa (MC_NUCLEO serve para testes).
fn core_exe() -> PathBuf {
    if let Some(path) = std::env::var_os("MC_NUCLEO") {
        return PathBuf::from(path);
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.join("mcc.exe")))
        .unwrap_or_else(|| PathBuf::from("mcc.exe"))
}

/// Acha o Git e garante que ele esteja no PATH deste programa (e do nucleo,
/// que herda o PATH). Logo depois de instalar, o PATH ainda nao foi atualizado.
fn find_git() -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    if std::env::split_paths(&path).any(|dir| dir.join("git.exe").is_file()) {
        return true;
    }
    let candidates = ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .iter()
        .filter_map(|var| std::env::var_os(var).map(PathBuf::from))
        .flat_map(|base| [base.join("Git").join("cmd"), base.join("Programs").join("Git").join("cmd")]);
    for folder in candidates {
        if folder.join("git.exe").is_file() {
            let mut dirs: Vec<PathBuf> = vec![folder];
            dirs.extend(std::env::split_paths(&path));
            if let Ok(joined) = std::env::join_paths(dirs) {
                std::env::set_var("PATH", joined);
            }
            return true;
        }
    }
    false
}

fn git(folder: &Path, args: &[&str]) -> Result<String, String> {
    let output = hidden(Command::new("git").arg("-C").arg(folder).args(args)).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

// ---------------------------------------------------------------- idioma

fn windows_is_portuguese() -> bool {
    #[cfg(windows)]
    unsafe {
        extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        (GetUserDefaultUILanguage() & 0x3ff) == 0x16
    }
    #[cfg(not(windows))]
    false
}

#[tauri::command]
fn idioma() -> String {
    let chosen = group_folder()
        .map(|f| read_json(&f.join(".runtime").join("local.json")))
        .and_then(|local| local["idioma"].as_str().map(String::from))
        .unwrap_or_default();
    if chosen == "pt" || chosen == "en" {
        return chosen;
    }
    if windows_is_portuguese() { "pt".into() } else { "en".into() }
}

#[tauri::command]
fn versao_app() -> String {
    env!("CARGO_PKG_VERSION").into()
}

// ---------------------------------------------------------------- nucleo

#[tauri::command]
fn pasta_grupo() -> Option<String> {
    group_folder().map(|f| f.to_string_lossy().to_string())
}

#[tauri::command]
fn iniciar(app: AppHandle, core: State<Core>, args: Vec<String>) -> Result<(), String> {
    let mut running = core.running.lock().map_err(|e| e.to_string())?;
    if *running {
        return Err("ocupado".into());
    }
    let folder = group_folder().ok_or("Pasta do grupo não configurada.")?;
    find_git();
    let mut child = hidden(
        Command::new(core_exe())
            .arg("--pasta")
            .arg(&folder)
            .arg("-Gui")
            .arg("-ParentPid")
            .arg(std::process::id().to_string())
            .args(&args),
    )
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .map_err(|e| format!("Não consegui abrir o núcleo ({}): {e}", core_exe().display()))?;

    *core.stdin.lock().map_err(|e| e.to_string())? = child.stdin.take();
    *running = true;

    // Cada linha que o nucleo escreve vira um evento para a janela.
    let forward = |stream: Box<dyn Read + Send>, app: AppHandle| {
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stream);
            let mut buffer = Vec::new();
            loop {
                buffer.clear();
                match reader.read_until(b'\n', &mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let text = String::from_utf8_lossy(&buffer).trim_end_matches(['\r', '\n']).to_string();
                        let _ = app.emit("nucleo", json!({ "tipo": "linha", "texto": text }));
                    }
                }
            }
        })
    };
    let out = forward(Box::new(child.stdout.take().unwrap()), app.clone());
    let err = forward(Box::new(child.stderr.take().unwrap()), app.clone());
    std::thread::spawn(move || {
        let _ = out.join();
        let _ = err.join();
        let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
        let state = app.state::<Core>();
        if let Ok(mut stdin) = state.stdin.lock() {
            *stdin = None;
        }
        if let Ok(mut running) = state.running.lock() {
            *running = false;
        }
        let _ = app.emit("nucleo", json!({ "tipo": "fim", "codigo": code }));
    });
    Ok(())
}

#[tauri::command]
fn enviar(core: State<Core>, texto: String) -> Result<(), String> {
    let mut stdin = core.stdin.lock().map_err(|e| e.to_string())?;
    let input = stdin.as_mut().ok_or("O núcleo não está aberto.")?;
    input.write_all(format!("{texto}\n").as_bytes()).map_err(|e| e.to_string())?;
    input.flush().map_err(|e| e.to_string())
}

#[tauri::command]
fn sair(app: AppHandle) {
    app.exit(0);
}

// ---------------------------------------------------------------- primeira vez

#[tauri::command]
fn git_instalado() -> bool {
    find_git()
}

#[tauri::command]
async fn instalar_git() -> bool {
    let _ = Command::new("winget")
        .args(["install", "--id", "Git.Git", "-e", "--source", "winget", "--accept-source-agreements", "--accept-package-agreements"])
        .status();
    find_git()
}

fn repo_key(url: &str) -> String {
    url.trim().trim_end_matches('/').trim_end_matches(".git").to_lowercase()
}

/// Baixa o servidor do grupo (git clone), grava o nick e lembra a pasta.
#[tauri::command]
async fn configurar_grupo(repo: String, nick: String, pasta: String) -> Result<String, String> {
    let repo = repo.trim().to_string();
    let folder = std::path::absolute(PathBuf::from(pasta.trim())).map_err(|e| e.to_string())?;
    if !find_git() {
        return Err("git".into());
    }
    if folder.join(".git").exists() {
        // ja existe um servidor nessa pasta (instalacao anterior): reaproveita
        let existing = git(&folder, &["remote", "get-url", "origin"]).unwrap_or_default();
        if repo_key(&existing) != repo_key(&repo) {
            return Err(format!("outro-grupo:{existing}"));
        }
    } else {
        if folder.exists() && std::fs::read_dir(&folder).map(|mut d| d.next().is_some()).unwrap_or(false) {
            return Err("pasta-ocupada".into());
        }
        let status = hidden(Command::new("git").arg("clone").arg(&repo).arg(&folder)).stdin(Stdio::null()).status().map_err(|e| e.to_string())?;
        if !status.success() {
            return Err("clone".into());
        }
    }
    if !folder.join("scripts").exists() && !folder.join("server").exists() {
        return Err("sem-programa".into());
    }
    git(&folder, &["config", "user.name", nick.trim()])?;
    if git(&folder, &["config", "user.email"]).unwrap_or_default().is_empty() {
        git(&folder, &["config", "user.email", &format!("{}@users.noreply.github.com", nick.replace(char::is_whitespace, ""))])?;
    }
    std::fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
    let saved = json!({ "pasta": folder.to_string_lossy() });
    std::fs::write(data_dir().join("grupo.json"), serde_json::to_string_pretty(&saved).unwrap_or_default()).map_err(|e| e.to_string())?;
    Ok(folder.to_string_lossy().to_string())
}

#[tauri::command]
fn sugestoes() -> Value {
    json!({
        "nick": std::env::var("USERNAME").unwrap_or_default(),
        "pasta": format!("{}\\MinecraftCompartilhado", std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())),
    })
}

// ---------------------------------------------------------------- ajustes deste PC

fn local_path() -> Result<PathBuf, String> {
    Ok(group_folder().ok_or("Pasta do grupo não configurada.")?.join(".runtime").join("local.json"))
}

#[tauri::command]
fn ajustes_locais() -> Value {
    local_path().map(|p| read_json(&p)).unwrap_or(Value::Null)
}

#[tauri::command]
fn salvar_ajustes(ajustes: Value) -> Result<(), String> {
    let path = local_path()?;
    let empty = ajustes.as_object().is_none_or(|o| o.is_empty());
    if empty {
        let _ = std::fs::remove_file(&path);
        return Ok(());
    }
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(&path, serde_json::to_string_pretty(&ajustes).unwrap_or_default() + "\n").map_err(|e| e.to_string())
}

#[tauri::command]
fn memoria_total_gb() -> u64 {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut status: MEMORYSTATUSEX = std::mem::zeroed();
        status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut status) != 0 {
            return (status.ullTotalPhys as f64 / 1_073_741_824.0).round() as u64;
        }
    }
    0
}

#[tauri::command]
fn whitelist_ligada() -> bool {
    group_folder()
        .and_then(|f| std::fs::read_to_string(f.join("server").join("server.properties")).ok())
        .is_some_and(|text| text.lines().any(|l| l.trim() == "white-list=true"))
}

// ---------------------------------------------------------------- arquivos

#[tauri::command]
async fn escolher_arquivos(nome: String, extensoes: Vec<String>, varios: bool) -> Vec<String> {
    let extensions: Vec<&str> = extensoes.iter().map(String::as_str).collect();
    let dialog = rfd::FileDialog::new().add_filter(&nome, &extensions);
    let picked = if varios { dialog.pick_files() } else { dialog.pick_file().map(|f| vec![f]) };
    picked.unwrap_or_default().into_iter().map(|p| p.to_string_lossy().to_string()).collect()
}

/// Os .jar de server/plugins ou server/mods.
#[tauri::command]
fn arquivos_servidor(pasta: String) -> Vec<Value> {
    let Some(folder) = group_folder() else { return Vec::new() };
    let mut files: Vec<Value> = std::fs::read_dir(folder.join("server").join(&pasta))
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("jar")))
                .map(|e| json!({ "nome": e.file_name().to_string_lossy(), "tamanho": e.metadata().map(|m| m.len()).unwrap_or(0) }))
                .collect()
        })
        .unwrap_or_default();
    files.sort_by_key(|f| f["nome"].as_str().unwrap_or("").to_lowercase());
    files
}

/// Poe e tira arquivos de server/plugins ou server/mods (o envio ao grupo e
/// feito depois pelo nucleo, com -SaveChanges).
#[tauri::command]
fn aplicar_arquivos(pasta: String, adicionar: Vec<String>, remover: Vec<String>) -> Result<(), String> {
    if pasta != "plugins" && pasta != "mods" {
        return Err("pasta inválida".into());
    }
    let target = group_folder().ok_or("Pasta do grupo não configurada.")?.join("server").join(&pasta);
    std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
    for name in remover {
        let name = Path::new(&name).file_name().ok_or("nome inválido")?;
        let _ = std::fs::remove_file(target.join(name));
    }
    for source in adicionar {
        let source = PathBuf::from(source);
        let name = source.file_name().ok_or("nome inválido")?;
        std::fs::copy(&source, target.join(name)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Copia os mods do grupo para a pasta de mods do Minecraft deste PC. So mexe
/// nos arquivos que ele mesmo colocou antes (lista guardada ao lado).
#[tauri::command]
fn copiar_mods() -> Result<Value, String> {
    let source = group_folder().ok_or("Pasta do grupo não configurada.")?.join("server").join("mods");
    let mods: Vec<PathBuf> = std::fs::read_dir(&source)
        .map(|e| e.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("jar"))).collect())
        .unwrap_or_default();
    if mods.is_empty() {
        return Ok(json!({ "estado": "sem-mods" }));
    }
    let game = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default().join(".minecraft");
    if !game.exists() {
        return Ok(json!({ "estado": "sem-jogo", "origem": source.to_string_lossy() }));
    }
    let target = game.join("mods");
    std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
    let manifest = target.join(".minecraft-compartilhado.json");
    let previous: Vec<String> = read_json(&manifest)["arquivos"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();
    let names: Vec<String> = mods.iter().filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string())).collect();
    // tira os mods do grupo que sairam; os que a pessoa colocou por conta propria ficam
    for name in previous.iter().filter(|n| !names.contains(n)) {
        let _ = std::fs::remove_file(target.join(name));
    }
    for file in &mods {
        std::fs::copy(file, target.join(file.file_name().unwrap())).map_err(|e| e.to_string())?;
    }
    std::fs::write(&manifest, json!({ "arquivos": names }).to_string()).map_err(|e| e.to_string())?;
    let others = std::fs::read_dir(&target)
        .map(|e| {
            e.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("jar")))
                .filter(|e| !names.contains(&e.file_name().to_string_lossy().to_string()))
                .count()
        })
        .unwrap_or(0);
    Ok(json!({ "estado": "ok", "copiados": names.len(), "outros": others, "destino": target.to_string_lossy() }))
}

/// Abre um site no navegador ou uma pasta no Explorador.
#[tauri::command]
fn abrir(alvo: String) {
    if alvo.starts_with("https://") {
        let _ = Command::new("rundll32").args(["url.dll,FileProtocolHandler", &alvo]).spawn();
        return;
    }
    let folder = match alvo.as_str() {
        "mods" | "plugins" => group_folder().map(|f| f.join("server").join(&alvo)),
        other => Some(PathBuf::from(other)),
    };
    if let Some(folder) = folder {
        let _ = std::fs::create_dir_all(&folder);
        let _ = Command::new("explorer").arg(folder).spawn();
    }
}

/// Impede duas janelas no mesmo PC (o mesmo nome que a janela antiga usava).
fn already_open() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
        use windows_sys::Win32::System::Threading::CreateMutexW;
        let name: Vec<u16> = "MinecraftCompartilhadoGui\0".encode_utf16().collect();
        let handle = CreateMutexW(std::ptr::null(), 1, name.as_ptr());
        // o handle fica aberto ate o programa fechar
        return !handle.is_null() && GetLastError() == ERROR_ALREADY_EXISTS;
    }
    #[cfg(not(windows))]
    false
}

fn main() {
    if already_open() {
        let text = if idioma() == "en" { "Minecraft Compartilhado is already open." } else { "O Minecraft Compartilhado já está aberto." };
        rfd::MessageDialog::new().set_title("Minecraft Compartilhado").set_description(text).show();
        return;
    }
    tauri::Builder::default()
        .manage(Core::default())
        .invoke_handler(tauri::generate_handler![
            idioma,
            versao_app,
            pasta_grupo,
            iniciar,
            enviar,
            sair,
            git_instalado,
            instalar_git,
            configurar_grupo,
            sugestoes,
            ajustes_locais,
            salvar_ajustes,
            memoria_total_gb,
            whitelist_ligada,
            escolher_arquivos,
            arquivos_servidor,
            aplicar_arquivos,
            copiar_mods,
            abrir,
        ])
        .on_window_event(|window, event| {
            // Fechar a janela com o servidor aberto precisa salvar antes: quem
            // decide e a janela, que recebe o pedido.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.emit("fechar", ());
            }
        })
        .run(tauri::generate_context!())
        .expect("erro ao abrir a janela");
}
