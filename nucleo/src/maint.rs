//! Modos de manutencao: tudo que nao e hostear. Cada um faz uma tarefa e
//! encerra o programa.

use crate::app::{text, version_newer, App, ICON_CLOSED, ICON_OPEN, ICON_SWAP, PROGRAM_REPO};
use crate::java::{self, type_label};
use crate::out::{emit, fail, gui, line, say};
use crate::{net, pack};
use chrono::{Local, TimeZone};
use regex::Regex;
use serde_json::{json, Value};
use std::path::Path;

/// Um commit que guarda um estado do mundo (e nao so a trava ou a configuracao).
const SAVE_PATTERN: &str = r"^(Mundo salvo|Backup automatico|Mundo restaurado)";

fn local_time(epoch: i64) -> String {
    Local.timestamp_opt(epoch, 0).single().map(|d| d.format("%d/%m/%Y %H:%M").to_string()).unwrap_or_default()
}

fn commit_time(app: &App, commit: &str) -> String {
    let epoch = app.git(&["log", "-1", "--format=%ct", commit]).ok().and_then(|e| e.trim().parse().ok()).unwrap_or(0);
    local_time(epoch)
}

// ---------------------------------------------------------------- status

pub fn status(app: &App) {
    let remote = app.remote_lock();
    if gui() {
        let local = app.read_lock();
        let pending = local.is_some_and(|l| text(&l, "host") == app.me) || app.ahead() > 0;
        let info = json!({
            "eu": app.me,
            "trava": remote,
            "pendente": pending,
            "rodandoAqui": app.local_session_running(),
            "semSinalMin": remote.as_ref().and_then(App::signal_age),
            "semSinal": remote.as_ref().is_some_and(|l| app.signal_stale(l)),
            "backupMin": app.backup_minutes,
            "discord": !app.webhook.is_empty(),
            "tunel": !app.tunnel_key.is_empty(),
            "tunelEndereco": app.tunnel_address,
            "tipoServidor": app.server_type,
            "versaoLoader": app.loader_version,
            "idioma": app.lang,
            "versaoMinecraft": app.config_text("versaoMinecraft"),
            "memoria": app.memory,
            "memoriaGrupo": app.config_text("memoria"),
            "fecharVazio": app.autoclose_minutes,
            "direta": app.direct_enabled,
            "versao": app.program_version,
            "versaoNova": app.newer_program_version(),
            "nucleo": env!("CARGO_PKG_VERSION"),
        });
        emit(&format!("STATUS@@{info}"));
        return;
    }
    match remote {
        Some(lock) => {
            say(&t!("Servidor ONLINE", "Server ONLINE"));
            app.show_lock(&lock);
        }
        None => say(&t!("Ninguém está hosteando agora.", "Nobody is hosting right now.")),
    }
}

// ---------------------------------------------------------------- discord

pub fn set_webhook(app: &App, value: &str) {
    let mut url = value.trim().to_string();
    if url == "ask" {
        line("");
        line(&t!(
            "No Discord: Editar canal > Integrações > Webhooks > Novo webhook > Copiar URL do webhook.",
            "In Discord: Edit Channel > Integrations > Webhooks > New Webhook > Copy Webhook URL."
        ));
        url = crate::out::ask_text(&t!(
            "Cole o link do webhook (ou deixe vazio para desligar os avisos)",
            "Paste the webhook link (or leave it empty to turn notifications off)"
        ));
    }
    if url == "off" {
        url.clear();
    }
    let valid = Regex::new(r"^https://([a-z]+\.)?discord(app)?\.com/api/webhooks/\d+/[\w-]+$").unwrap();
    if !url.is_empty() && !valid.is_match(&url) {
        fail(&t!(
            "Isso não parece um link de webhook do Discord. Ele começa com https://discord.com/api/webhooks/",
            "That doesn't look like a Discord webhook link. It starts with https://discord.com/api/webhooks/"
        ));
    }
    app.assert_idle(&t!("mudar a configuração", "change the settings"));
    if !url.is_empty() {
        say(&t!("Mandando uma mensagem de teste para o Discord...", "Sending a test message to Discord..."));
        let me = &app.me;
        let hello = tg!(
            "{ICON_OPEN} Avisos do **Minecraft Compartilhado** ligados por **{me}**. Este canal vai avisar quando o servidor abrir e fechar.",
            "{ICON_OPEN} **Minecraft Compartilhado** notifications turned on by **{me}**. This channel will be notified when the server opens and closes."
        );
        if !net::discord(&url, &hello) {
            fail(&t!(
                "O Discord não aceitou esse link. Confira se copiou o webhook inteiro e se ele ainda existe.",
                "Discord didn't accept that link. Check that you copied the whole webhook and that it still exists."
            ));
        }
    }
    app.update_config(&[("discordWebhook", json!(url))]).unwrap_or_else(|e| fail(&e));
    let what = if url.is_empty() { "Desliga" } else { "Liga" };
    if !app.commit_config(&format!("{what} os avisos no Discord ({})", app.me)) {
        say(&t!("A configuração já estava assim. Nada mudou.", "The settings were already like that. Nothing changed."));
    } else if url.is_empty() {
        say(&t!("Avisos no Discord desligados.", "Discord notifications turned off."));
    } else {
        say(&t!("Avisos no Discord ligados para o grupo todo.", "Discord notifications turned on for the whole group."));
    }
}

// ---------------------------------------------------------------- conexao direta e tunel

pub fn set_direct(app: &App, value: &str) {
    let on = value.trim().eq_ignore_ascii_case("on");
    app.assert_idle(&t!("mudar a configuração", "change the settings"));
    app.update_config(&[("conexaoDireta", json!(on))]).unwrap_or_else(|e| fail(&e));
    let what = if on { "Liga" } else { "Desliga" };
    if !app.commit_config(&format!("{what} a conexao direta ({})", app.me)) {
        say(&t!("A configuração já estava assim. Nada mudou.", "The settings were already like that. Nothing changed."));
    } else if on {
        say(&t!(
            "Conexão direta ligada. Quem hostear tenta abrir a porta no próprio roteador.",
            "Direct connection turned on. Whoever hosts will try to open the port on their own router."
        ));
    } else {
        say(&t!("Conexão direta desligada.", "Direct connection turned off."));
    }
}

pub fn set_tunnel(app: &App) {
    // A chave nunca passa pela linha de comando nem aparece na tela: vem pela entrada.
    let (mut key, mut address) = if gui() {
        (crate::out::read_line().unwrap_or_default(), crate::out::read_line().unwrap_or_default())
    } else {
        line("");
        line(&t!(
            "Túnel do playit.gg. Deixe a chave vazia para desligar e voltar ao Radmin.",
            "playit.gg tunnel. Leave the key empty to turn it off and go back to Radmin."
        ));
        let key = crate::out::ask_text(&t!("Chave secreta do agente", "Agent secret key"));
        let address = if key.is_empty() {
            String::new()
        } else {
            crate::out::ask_text(&t!("Endereço público do túnel (ex.: nome.gl.joinmc.link)", "Public tunnel address (e.g. name.gl.joinmc.link)"))
        };
        (key, address)
    };
    key = key.trim().to_string();
    address = address.trim().to_string();
    if key == "manter" {
        key = app.tunnel_key.clone(); // so troca o endereco, sem redigitar a chave
    }
    if key.is_empty() {
        address.clear();
    }
    if !key.is_empty() && !Regex::new(r"^[0-9a-fA-F]{32,}$").unwrap().is_match(&key) {
        fail(&t!(
            "Isso não parece a chave secreta do playit (ela é uma sequência longa de letras de a até f e números).",
            "That doesn't look like the playit secret key (it is a long sequence of numbers and the letters a to f)."
        ));
    }
    // o endereco pode ficar para depois: o playit so deixa criar o tunel (e mostra
    // o endereco) depois que o agente se conecta pela primeira vez
    if !key.is_empty() && !address.is_empty() && !Regex::new(r"^[A-Za-z0-9.-]+\.[A-Za-z]{2,}(:\d{1,5})?$").unwrap().is_match(&address) {
        fail(&t!(
            "O endereço do túnel deve ser como nome.gl.joinmc.link (com :porta no fim, se o playit mostrar uma).",
            "The tunnel address should look like name.gl.joinmc.link (with :port at the end, if playit shows one)."
        ));
    }
    app.assert_idle(&t!("mudar a configuração", "change the settings"));
    app.update_config(&[("tunelChave", json!(key)), ("tunelEndereco", json!(address))]).unwrap_or_else(|e| fail(&e));
    let what = if key.is_empty() { "Desliga" } else { "Liga" };
    if !app.commit_config(&format!("{what} o tunel do playit.gg ({})", app.me)) {
        say(&t!("A configuração já estava assim. Nada mudou.", "The settings were already like that. Nothing changed."));
    } else if key.is_empty() {
        say(&t!("Túnel desligado. O grupo volta a usar o Radmin.", "Tunnel turned off. The group goes back to using Radmin."));
    } else if address.is_empty() {
        say(&t!(
            "Chave do túnel gravada. Falta o endereço: hosteie uma vez, crie o túnel no site do playit e volte aqui para preencher.",
            "Tunnel key saved. The address is still missing: host once, create the tunnel on the playit site and come back here to fill it in."
        ));
    } else {
        say(&t!(
            "Túnel ligado para o grupo todo. Endereço para entrar: {address}",
            "Tunnel turned on for the whole group. Address to join: {address}"
        ));
    }
}

// ---------------------------------------------------------------- sincronizar

pub fn sync(app: &App) {
    // Para quem so joga: traz plugins/mods/configuracao mais recentes sem hostear.
    let mine = app.read_lock().is_some_and(|l| text(&l, "host") == app.me);
    if mine || app.dirty() {
        fail(&t!(
            "Este PC tem uma sessão ou alterações que ainda não foram enviadas. Envie o mundo primeiro.",
            "This PC has a session or changes that haven't been uploaded yet. Upload the world first."
        ));
    }
    if !app.fast_forward() {
        fail(&t!("Seu repositório local divergiu do GitHub.", "Your local repository has diverged from GitHub."));
    }
    say(&t!("Este PC está com a versão mais recente do servidor.", "This PC has the latest version of the server."));
}

// ---------------------------------------------------------------- versao e tipo do servidor

pub fn list_versions(app: &App) {
    let data = net::get_json("https://fill.papermc.io/v3/projects/paper/versions", 20).unwrap_or_else(|error| {
        fail(&t!(
            "Não consegui consultar a lista de versões do Minecraft. ({error})",
            "Couldn't fetch the list of Minecraft versions. ({error})"
        ))
    });
    let release = Regex::new(r"^\d+(\.\d+){1,2}$").unwrap();
    let versions: Vec<Value> = data["versions"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|entry| {
                    let id = entry["version"]["id"].as_str()?;
                    release.is_match(id).then(|| json!({ "id": id, "java": entry["version"]["java"]["version"]["minimum"].as_u64().unwrap_or(0) }))
                })
                .take(15)
                .collect()
        })
        .unwrap_or_default();
    let current = app.config_text("versaoMinecraft");
    if gui() {
        emit(&format!("VERSIONS@@{}", json!({ "tipo": app.server_type, "atual": current, "versoes": versions })));
        return;
    }
    let kind = &app.server_type;
    say(&t!("Servidor atual: {kind} {current}. Versões disponíveis:", "Current server: {kind} {current}. Available versions:"));
    for version in versions {
        line(&format!("    {}  (Java {})", text(&version, "id"), version["java"]));
    }
}

fn world_folders(app: &App) -> Vec<&'static str> {
    ["world", "world_nether", "world_the_end"].into_iter().filter(|f| app.server_dir.join(f).exists()).collect()
}

fn remove_world(app: &App, folders: &[&str]) -> Result<(), String> {
    for folder in folders {
        app.git(&["rm", "-r", "--quiet", "--ignore-unmatch", &format!("server/{folder}")])?;
        let _ = std::fs::remove_dir_all(app.server_dir.join(folder));
    }
    Ok(())
}

pub fn set_server(app: &App, value: &str) {
    let parts: Vec<&str> = value.trim().split('|').collect();
    let kind = parts.first().unwrap_or(&"").to_lowercase();
    let mc = parts.get(1).unwrap_or(&"").trim().to_string();
    if !java::SERVER_TYPES.contains(&kind.as_str()) {
        fail(&t!("Tipo de servidor inválido. Use paper, fabric, neoforge ou forge.", "Invalid server type. Use paper, fabric, neoforge or forge."));
    }
    if !Regex::new(r"^\d+(\.\d+){1,2}$").unwrap().is_match(&mc) {
        fail(&t!("Versão do Minecraft inválida.", "Invalid Minecraft version."));
    }
    let label = type_label(&kind);
    app.assert_idle(&t!("trocar o servidor", "change the server"));

    say(&t!("Conferindo se existe {label} para o Minecraft {mc}...", "Checking whether {label} exists for Minecraft {mc}..."));
    let java_min = java::java_minimum(&mc);
    if kind == "paper" && java_min.is_none() {
        fail(&t!("O Paper não tem a versão {mc}.", "Paper doesn't have version {mc}."));
    }
    // A versao do carregador de mods fica fixada no config.json. Um modpack pode
    // pedir uma versao especifica (quarto campo); senao vale a mais recente.
    let mut loader = String::new();
    if kind != "paper" {
        loader = parts.get(3).unwrap_or(&"").trim().to_string();
        if !loader.is_empty() && !Regex::new(r"^[\w.+-]+$").unwrap().is_match(&loader) {
            fail(&t!("Versão do carregador de mods inválida.", "Invalid mod loader version."));
        }
        if loader.is_empty() {
            loader = java::resolve_loader(&kind, &mc);
        }
        if loader.is_empty() {
            fail(&t!("O {label} não tem versão para o Minecraft {mc}.", "{label} doesn't have a version for Minecraft {mc}."));
        }
    }

    // O Paper guarda o mundo de um jeito e os servidores com mods de outro: um
    // lado nao abre o mundo do outro. Por isso trocar entre Paper e mods so e
    // aceito com "mundo-novo", que tira o mundo atual do servidor (ele continua
    // guardado nos saves).
    let current = app.config_text("tipoServidor").to_lowercase();
    let current = if java::SERVER_TYPES.contains(&current.as_str()) { current } else { "paper".into() };
    let folders = world_folders(app);
    let new_world = parts.get(2).is_some_and(|p| *p == "mundo-novo");
    let reset_world = ((kind == "paper") != (current == "paper")) && !folders.is_empty();
    if reset_world && !new_world {
        fail(&t!(
            "Trocar entre Paper e um servidor com mods exige começar um mundo novo, porque um não abre o mundo do outro. Pela janela do programa (Opções) isso é feito com confirmação.",
            "Switching between Paper and a modded server requires starting a new world, because one can't open the other's world. In the program window (Options) this is done with a confirmation."
        ));
    }
    let mut changes = vec![("tipoServidor", json!(kind)), ("versaoLoader", json!(loader)), ("versaoMinecraft", json!(mc))];
    if let Some(minimum) = java_min {
        changes.push(("javaVersao", json!(minimum)));
    }
    app.update_config(&changes).unwrap_or_else(|e| fail(&e));
    app.git_or_fail(&["add", &app.config_relative()]);
    if reset_world {
        remove_world(app, &folders).unwrap_or_else(|e| fail(&e));
    }
    if app.nothing_staged() {
        say(&t!("O servidor já estava assim. Nada mudou.", "The server was already like that. Nothing changed."));
        return;
    }
    let extra = if reset_world { ", mundo novo" } else { "" };
    app.commit(&format!("Servidor: {label} {mc}{extra} (por {})", app.me)).unwrap_or_else(|e| fail(&e));
    if !app.push_with_retry() {
        let _ = app.git(&["reset", "--hard", "--quiet", "HEAD~1"]);
        fail(&t!("Não consegui enviar a configuração para o GitHub. Nada foi alterado.", "Couldn't upload the settings to GitHub. Nothing was changed."));
    }
    let me = &app.me;
    let mut notice = tg!(
        "{ICON_SWAP} **{me}** mudou o servidor para **{label} {mc}**. Todo mundo precisa jogar nessa versão do Minecraft.",
        "{ICON_SWAP} **{me}** changed the server to **{label} {mc}**. Everyone needs to play on this Minecraft version."
    );
    if reset_world {
        notice.push_str(&tg!(
            " O servidor vai começar um mundo novo; o anterior continua guardado nos saves.",
            " The server will start a new world; the previous one is still kept in the saves."
        ));
    }
    app.discord(&notice);
    say(&t!("Servidor configurado: {label} {mc}. O próximo host baixa o que faltar.", "Server set to {label} {mc}. The next host downloads whatever is missing."));
    if reset_world {
        say(&t!(
            "Um mundo novo será criado na próxima vez que o servidor abrir. O anterior continua guardado nos saves.",
            "A new world will be created the next time the server opens. The previous one is still kept in the saves."
        ));
    }
}

// ---------------------------------------------------------------- modpacks

pub fn inspect_pack(value: &str) {
    let path = value.trim().trim_matches('"');
    let info = pack::info(Path::new(path))
        .unwrap_or_else(|error| fail(&t!("Não consegui abrir esse arquivo como modpack. ({error})", "Couldn't open that file as a modpack. ({error})")));
    if gui() {
        emit(&format!("PACK@@{}", serde_json::to_string(&info).unwrap_or_default()));
        return;
    }
    let name = &info.nome;
    say(&format!("Modpack: {name}"));
    if let Value::Object(fields) = serde_json::to_value(&info).unwrap_or_default() {
        for (key, value) in fields {
            line(&format!("    {key}: {}", value.as_str().map(String::from).unwrap_or(value.to_string())));
        }
    }
}

pub fn import_pack(app: &App, value: &str) {
    let parts: Vec<&str> = value.split('|').collect();
    let path = parts.first().unwrap_or(&"").trim().trim_matches('"').to_string();
    let kind = parts.get(1).unwrap_or(&"").trim().to_lowercase();
    let mc = parts.get(2).unwrap_or(&"").trim().to_string();
    let mut loader = parts.get(3).unwrap_or(&"").trim().to_string();
    let new_world = parts.get(4).is_some_and(|p| *p == "mundo-novo");
    if !["fabric", "neoforge", "forge"].contains(&kind.as_str()) {
        fail(&t!("O modpack precisa ser de Fabric, NeoForge ou Forge.", "The modpack must be for Fabric, NeoForge or Forge."));
    }
    if !Regex::new(r"^\d+(\.\d+){1,2}$").unwrap().is_match(&mc) {
        fail(&t!("Versão do Minecraft inválida.", "Invalid Minecraft version."));
    }
    if !loader.is_empty() && !Regex::new(r"^[\w.+-]+$").unwrap().is_match(&loader) {
        fail(&t!("Versão do carregador de mods inválida.", "Invalid mod loader version."));
    }
    let label = type_label(&kind);
    let info = pack::info(Path::new(&path))
        .unwrap_or_else(|error| fail(&t!("Não consegui abrir esse arquivo como modpack. ({error})", "Couldn't open that file as a modpack. ({error})")));
    if info.formato == "cliente-curseforge" {
        fail(&t!(
            "Esse é o pacote do CurseForge para o jogo (só tem a lista dos mods). Baixe o \"Server Pack\" na página do modpack, na aba Files.",
            "That is the CurseForge pack for the game (it only has the list of mods). Download the \"Server Pack\" from the modpack page, in the Files tab."
        ));
    }
    if info.formato == "desconhecido" {
        fail(&t!(
            "Não achei mods dentro desse arquivo. Ele precisa ser um Server Pack (.zip com a pasta mods) ou um .mrpack.",
            "Couldn't find mods inside that file. It needs to be a Server Pack (.zip with a mods folder) or a .mrpack."
        ));
    }
    app.assert_idle(&t!("importar um modpack", "import a modpack"));
    if loader.is_empty() {
        loader = java::resolve_loader(&kind, &mc);
    }
    if loader.is_empty() {
        fail(&t!("O {label} não tem versão para o Minecraft {mc}.", "{label} doesn't have a version for Minecraft {mc}."));
    }
    let java_min = java::java_minimum(&mc);
    let current = app.config_text("tipoServidor").to_lowercase();
    let folders = world_folders(app);
    if (current.is_empty() || current == "paper") && !folders.is_empty() && !new_world {
        fail(&t!(
            "O servidor atual é Paper: importar um modpack exige começar um mundo novo. Pela janela do programa (Opções) isso é feito com confirmação.",
            "The current server is Paper: importing a modpack requires starting a new world. In the program window (Options) this is done with a confirmation."
        ));
    }
    let reset_world = new_world && !folders.is_empty();
    let name = &info.nome;
    say(&t!("Importando o modpack {name}...", "Importing the modpack {name}..."));
    let result = (|| -> Result<usize, String> {
        let copied = pack::copy_files(Path::new(&path), &info, &app.server_dir)?;
        if let Some(big) = big_file(&app.server_dir) {
            return Err(t!("O arquivo {big} tem mais de 95 MB e o GitHub não aceita.", "The file {big} is larger than 95 MB and GitHub doesn't accept it."));
        }
        if reset_world {
            remove_world(app, &folders)?;
        }
        let mut changes = vec![("tipoServidor", json!(kind)), ("versaoMinecraft", json!(mc)), ("versaoLoader", json!(loader))];
        if let Some(minimum) = java_min {
            changes.push(("javaVersao", json!(minimum)));
        }
        app.update_config(&changes)?;
        app.add_world()?;
        let mut message = format!("Modpack importado: {name} ({label} {mc})");
        message.truncate(110);
        app.commit(&format!("{message} (por {})", app.me))?;
        Ok(copied)
    })();
    let copied = match result {
        Ok(copied) => copied,
        Err(error) => {
            // volta tudo ao que estava (a pasta estava limpa antes de comecar)
            let _ = app.git(&["reset", "--hard", "--quiet", "HEAD"]);
            let _ = app.git(&["clean", "-fd", "--quiet"]);
            fail(&t!("A importação falhou e nada foi alterado. ({error})", "The import failed and nothing was changed. ({error})"));
        }
    };
    if !app.push_with_retry() {
        let _ = app.git(&["reset", "--hard", "--quiet", "HEAD~1"]);
        let _ = app.git(&["clean", "-fd", "--quiet"]);
        fail(&t!("Não consegui enviar para o GitHub. Nada foi alterado.", "Couldn't upload to GitHub. Nothing was changed."));
    }
    let me = &app.me;
    let mut notice = tg!(
        "{ICON_SWAP} **{me}** instalou o modpack **{name}** no servidor ({label} {loader}, Minecraft {mc}). Todos precisam do mesmo modpack para entrar.",
        "{ICON_SWAP} **{me}** installed the modpack **{name}** on the server ({label} {loader}, Minecraft {mc}). Everyone needs the same modpack to join."
    );
    if reset_world {
        notice.push_str(&tg!(" O servidor vai começar um mundo novo.", " The server will start a new world."));
    }
    app.discord(&notice);
    say(&t!(
        "Modpack importado: {copied} arquivos. Servidor: {label} {loader}, Minecraft {mc}.",
        "Modpack imported: {copied} files. Server: {label} {loader}, Minecraft {mc}."
    ));
    if reset_world {
        say(&t!(
            "Um mundo novo será criado na próxima vez que o servidor abrir. O anterior continua guardado nos saves.",
            "A new world will be created the next time the server opens. The previous one is still kept in the saves."
        ));
    }
}

/// Algum arquivo do grupo maior que o GitHub aceita? (fora o que cada PC baixa)
fn big_file(server_dir: &Path) -> Option<String> {
    fn walk(folder: &Path, top: bool) -> Option<String> {
        for entry in std::fs::read_dir(folder).ok()?.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if path.is_dir() {
                if top && ["libraries", "versions", "cache", "logs"].contains(&name.as_str()) {
                    continue;
                }
                if let Some(found) = walk(&path, false) {
                    return Some(found);
                }
            } else if !top && entry.metadata().map(|m| m.len()).unwrap_or(0) > 95 * 1_048_576 {
                return Some(name);
            }
        }
        None
    }
    walk(server_dir, true)
}

// ---------------------------------------------------------------- plugins e mods

pub fn save_changes(app: &App, message: &str) {
    let mut message = message.replace(['\r', '\n'], " ").trim().to_string();
    if message.is_empty() {
        message = "Arquivos do servidor atualizados".into();
    }
    message.truncate(100);
    // Igual as outras tarefas de manutencao, mas aqui as alteracoes locais sao
    // justamente o que se quer enviar.
    if app.remote_lock().is_some() {
        fail(&t!("O servidor está aberto. Espere fechar para mudar plugins ou mods.", "The server is open. Wait for it to close to change plugins or mods."));
    }
    if app.read_lock().is_some() || app.ahead() > 0 {
        fail(&t!(
            "Este PC tem uma sessão que ainda não foi enviada. Envie o mundo primeiro.",
            "This PC has a session that hasn't been uploaded yet. Upload the world first."
        ));
    }
    if !app.fast_forward() {
        fail(&t!(
            "Não consegui juntar com o que está no GitHub. Atualize a janela e tente de novo.",
            "Couldn't merge with what is on GitHub. Refresh the window and try again."
        ));
    }
    for folder in ["plugins", "mods"] {
        if let Ok(entries) = std::fs::read_dir(app.server_dir.join(folder)) {
            for entry in entries.flatten() {
                if entry.metadata().map(|m| m.len()).unwrap_or(0) > 95 * 1_048_576 {
                    let big = entry.file_name().to_string_lossy().to_string();
                    fail(&t!(
                        "O arquivo {big} tem mais de 95 MB e o GitHub não aceita. Remova-o.",
                        "The file {big} is larger than 95 MB and GitHub doesn't accept it. Remove it."
                    ));
                }
            }
        }
    }
    app.add_world().unwrap_or_else(|e| fail(&e));
    if app.nothing_staged() {
        say(&t!("Nada mudou.", "Nothing changed."));
        return;
    }
    app.commit(&format!("{message} (por {})", app.me)).unwrap_or_else(|e| fail(&e));
    if !app.push_with_retry() {
        let _ = app.git(&["reset", "--soft", "--quiet", "HEAD~1"]);
        fail(&t!(
            "Não consegui enviar para o GitHub. As alterações continuam neste PC; tente de novo.",
            "Couldn't upload to GitHub. The changes are still on this PC; try again."
        ));
    }
    say(&t!(
        "Alterações enviadas. Valem a partir da próxima vez que o servidor abrir.",
        "Changes uploaded. They apply from the next time the server opens."
    ));
}

// ---------------------------------------------------------------- atualizar o programa

fn powershell_syntax_ok(path: &Path) -> bool {
    let literal = path.to_string_lossy().replace('\'', "''");
    let script = format!("$e=$null; [void][System.Management.Automation.Language.Parser]::ParseFile('{literal}',[ref]$null,[ref]$e); $e.Count");
    let output = java::hidden(std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script]))
        .stdin(std::process::Stdio::null())
        .output();
    output.map(|o| String::from_utf8_lossy(&o.stdout).trim() == "0").unwrap_or(false)
}

pub fn update_program(app: &App) {
    app.assert_idle(&t!("atualizar o programa", "update the program"));
    let _ = std::fs::remove_file(app.runtime_dir.join("versao-check.json"));
    let latest = app.newer_program_version();
    if latest.is_empty() {
        let current = &app.program_version;
        say(&t!("O programa já está na versão mais recente ({current}).", "The program is already on the latest version ({current})."));
        return;
    }
    say(&t!("Baixando a versão {latest} do programa...", "Downloading version {latest} of the program..."));
    let staging = app.runtime_dir.join("atualizacao");
    let _ = std::fs::remove_dir_all(&staging);
    let files = ["host.ps1", "gui.ps1", "app.ico", "versao.txt"];
    let downloaded = (|| -> Result<(), String> {
        for file in files {
            let url = format!("https://raw.githubusercontent.com/{PROGRAM_REPO}/v{latest}/scripts/{file}");
            net::download(&url, &staging.join(file))?;
        }
        // nao troca nada se algum script vier quebrado
        for file in ["host.ps1", "gui.ps1"] {
            if !powershell_syntax_ok(&staging.join(file)) {
                return Err(t!("{file} veio com erro", "{file} came with errors"));
            }
        }
        if std::fs::read_to_string(staging.join("versao.txt")).unwrap_or_default().trim() != latest {
            return Err(t!("a versão baixada não confere", "the downloaded version does not match"));
        }
        Ok(())
    })();
    if let Err(error) = downloaded {
        let _ = std::fs::remove_dir_all(&staging);
        fail(&t!("Não consegui baixar a atualização. Nada foi alterado. ({error})", "Couldn't download the update. Nothing was changed. ({error})"));
    }
    let scripts = app.root.join("scripts");
    for file in files {
        let _ = std::fs::copy(staging.join(file), scripts.join(file));
    }
    let _ = std::fs::remove_dir_all(&staging);
    app.git_or_fail(&["add", "-A", "--", "scripts"]);
    if app.nothing_staged() {
        say(&t!("O programa já estava igual à versão mais recente.", "The program was already the same as the latest version."));
        return;
    }
    app.commit(&format!("Atualiza o programa para a versao {latest} (por {})", app.me)).unwrap_or_else(|e| fail(&e));
    if !app.push_with_retry() {
        let _ = app.git(&["reset", "--hard", "--quiet", "HEAD~1"]);
        fail(&t!("Não consegui enviar a atualização para o GitHub. Nada foi alterado.", "Couldn't upload the update to GitHub. Nothing was changed."));
    }
    say(&t!(
        "Programa atualizado para a versão {latest}. Feche e abra o programa de novo.",
        "Program updated to version {latest}. Close and reopen the program."
    ));
    let _ = version_newer; // (mantem o uso explicito da comparacao de versoes neste modulo)
}

// ---------------------------------------------------------------- saves

pub fn list_saves(app: &App) {
    let reference = if app.has_remote { app.remote_ref() } else { "HEAD".into() };
    let log = app.git(&["log", &reference, "--first-parent", "--format=%H|%ct|%s"]).unwrap_or_default();
    let pattern = Regex::new(SAVE_PATTERN).unwrap();
    let mut saves = Vec::new();
    let mut total = 0;
    for entry in log.lines() {
        let mut parts = entry.splitn(3, '|');
        let (Some(id), Some(epoch), Some(subject)) = (parts.next(), parts.next(), parts.next()) else { continue };
        if !pattern.is_match(subject) {
            continue;
        }
        total += 1;
        if saves.len() < 200 {
            saves.push(json!({ "id": id, "quando": local_time(epoch.parse().unwrap_or(0)), "texto": subject }));
        }
    }
    if gui() {
        emit(&format!("SAVES@@{}", json!({ "total": total, "mb": app.git_folder_mb(), "saves": saves })));
        return;
    }
    say(&t!("Saves guardados: {total}", "Saves kept: {total}"));
    for save in saves {
        let id = text(&save, "id");
        line(&format!("    {}  {}  {}", &id[..8.min(id.len())], text(&save, "quando"), text(&save, "texto")));
    }
}

pub fn restore(app: &App, target: &str) {
    let target = target.trim();
    if !Regex::new(r"^[0-9a-f]{7,40}$").unwrap().is_match(target) {
        fail(&t!("Save inválido.", "Invalid save."));
    }
    app.assert_idle(&t!("restaurar um save", "restore a save"));
    if !app.git_ok(&["merge-base", "--is-ancestor", target, "HEAD"]) {
        fail(&t!(
            "Esse save não faz parte do histórico deste servidor (ele pode ter sido compactado).",
            "That save isn't part of this server's history (it may have been compacted)."
        ));
    }
    let when = commit_time(app, target);
    say(&t!("Restaurando o mundo para o save de {when}...", "Restoring the world to the save from {when}..."));
    // Troca so a pasta server/ pela daquele save. O programa e a configuracao
    // continuam os atuais, e o mundo de agora fica guardado no historico.
    let changed = app
        .git(&["rm", "-r", "--quiet", "--ignore-unmatch", "server"])
        .and_then(|_| app.git(&["checkout", target, "--", "server"]))
        .and_then(|_| app.git(&["add", "-A"]));
    if let Err(error) = changed {
        let _ = app.git(&["reset", "--hard", "--quiet", "HEAD"]);
        fail(&t!("Não consegui restaurar esse save. Nada foi alterado. ({error})", "Couldn't restore that save. Nothing was changed. ({error})"));
    }
    if app.nothing_staged() {
        say(&t!("O mundo atual já é igual a esse save. Nada mudou.", "The current world is already the same as that save. Nothing changed."));
        return;
    }
    app.commit(&format!("Mundo restaurado para o save de {when} (por {})", app.me)).unwrap_or_else(|e| fail(&e));
    if !app.push_with_retry() {
        let _ = app.git(&["reset", "--hard", "--quiet", "HEAD~1"]);
        fail(&t!("Não consegui enviar para o GitHub. Nada foi alterado.", "Couldn't upload to GitHub. Nothing was changed."));
    }
    let me = &app.me;
    app.discord(&tg!("\u{21A9} **{me}** restaurou o mundo para o save de {when}.", "\u{21A9} **{me}** restored the world to the save from {when}."));
    say(&t!(
        "Mundo restaurado para o save de {when}. O mundo que estava antes continua guardado no histórico.",
        "World restored to the save from {when}. The world from before is still kept in the history."
    ));
}

/// Cria um commit novo com os mesmos arquivos, autor e data de `source`, em
/// cima de `parent` (ou sem pai). Usado para compactar o historico: nada do
/// mundo e reescrito, so a "linha do tempo" fica mais curta.
fn copy_commit(app: &App, source: &str, parent: Option<&str>, message: Option<&str>) -> Result<String, String> {
    let meta = app.git(&["log", "-1", "--format=%an%n%ae%n%aI%n%cn%n%ce%n%cI", source])?;
    let meta: Vec<&str> = meta.lines().collect();
    if meta.len() < 6 {
        return Err("commit sem dados".into());
    }
    let message = match message {
        Some(text) => text.to_string(),
        None => app.git(&["log", "-1", "--format=%B", source])?.trim_end().to_string(),
    };
    let message_file = app.runtime_dir.join("commit-msg.txt");
    std::fs::create_dir_all(&app.runtime_dir).map_err(|e| e.to_string())?;
    std::fs::write(&message_file, format!("{message}\n")).map_err(|e| e.to_string())?;
    let tree = format!("{source}^{{tree}}");
    let file = message_file.to_string_lossy().to_string();
    let mut args = vec!["commit-tree", tree.as_str()];
    if let Some(parent) = parent {
        args.extend(["-p", parent]);
    }
    args.extend(["-F", file.as_str()]);
    let env = [
        ("GIT_AUTHOR_NAME", meta[0]),
        ("GIT_AUTHOR_EMAIL", meta[1]),
        ("GIT_AUTHOR_DATE", meta[2]),
        ("GIT_COMMITTER_NAME", meta[3]),
        ("GIT_COMMITTER_EMAIL", meta[4]),
        ("GIT_COMMITTER_DATE", meta[5]),
    ];
    let result = app.git_env(&args, &env).map(|s| s.trim().to_string());
    let _ = std::fs::remove_file(&message_file);
    result
}

pub fn prune(app: &App, keep: usize) {
    if keep < 5 {
        fail(&t!("Mantenha pelo menos os 5 saves mais recentes.", "Keep at least the 5 most recent saves."));
    }
    app.assert_idle(&t!("compactar o histórico", "compact the history"));
    let log = app.git_or_fail(&["log", "--first-parent", "--format=%H|%s", "HEAD"]);
    let entries: Vec<(&str, &str)> = log.lines().filter_map(|l| l.split_once('|')).collect();
    let pattern = Regex::new(SAVE_PATTERN).unwrap();
    let save_indexes: Vec<usize> = entries.iter().enumerate().filter(|(_, (_, s))| pattern.is_match(s)).map(|(i, _)| i).collect();
    let total = save_indexes.len();
    // O novo comeco do historico e o commit logo antes do N-esimo save: assim os
    // N saves mais recentes continuam inteiros e restauraveis.
    let base_index = if total > keep { save_indexes[keep - 1] + 1 } else { 0 };
    if base_index < 1 || base_index + 1 >= entries.len() {
        say(&t!("O histórico tem {total} saves. Nada para compactar.", "The history has {total} saves. Nothing to compact."));
        return;
    }
    let old_tip = entries[0].0;
    let base = entries[base_index].0;
    let base_when = commit_time(app, base);
    let size_before = app.git_folder_mb();
    let removed = total - keep;
    say(&t!(
        "Compactando: ficam os {keep} saves mais recentes; os {removed} mais antigos saem do histórico...",
        "Compacting: the {keep} most recent saves stay; the {removed} oldest leave the history..."
    ));
    let rebuilt = (|| -> Result<String, String> {
        let mut tip = copy_commit(app, base, None, Some(&format!("Historico compactado: comeca em {base_when}")))?;
        for i in (0..base_index).rev() {
            tip = copy_commit(app, entries[i].0, Some(&tip), None)?;
        }
        Ok(tip)
    })();
    let new_tip = rebuilt.unwrap_or_else(|e| fail(&e));
    // o mundo nao pode mudar em nada: o ultimo commit novo tem os mesmos arquivos do antigo
    let tree_of = |c: &str| app.git(&["rev-parse", &format!("{c}^{{tree}}")]).unwrap_or_default();
    if tree_of(old_tip) != tree_of(&new_tip) {
        fail(&t!("A conferência do histórico novo falhou. Nada foi alterado.", "The check of the new history failed. Nothing was changed."));
    }
    let branch_ref = format!("refs/heads/{}", app.branch);
    app.git_or_fail(&["update-ref", &branch_ref, &new_tip, old_tip]);
    let lease = format!("--force-with-lease={}:{old_tip}", app.branch);
    if !app.git_live(&["push", &lease, "origin", &app.branch]) {
        let _ = app.git(&["update-ref", &branch_ref, old_tip, &new_tip]);
        fail(&t!(
            "Não consegui enviar o histórico compactado para o GitHub. Nada foi alterado.",
            "Couldn't upload the compacted history to GitHub. Nothing was changed."
        ));
    }
    // apaga deste PC os saves antigos (no GitHub eles somem sozinhos depois de um tempo)
    let _ = app.git(&["reflog", "expire", "--expire=now", "--all"]);
    let _ = app.git(&["gc", "--prune=now", "--quiet"]);
    let me = &app.me;
    app.discord(&tg!(
        "{ICON_SWAP} **{me}** compactou o histórico do mundo: ficaram os {keep} saves mais recentes.",
        "{ICON_SWAP} **{me}** compacted the world history: the {keep} most recent saves were kept."
    ));
    let size_after = app.git_folder_mb();
    say(&t!(
        "Histórico compactado: de {total} para {keep} saves. Pasta .git neste PC: {size_before} MB -> {size_after} MB.",
        "History compacted: from {total} to {keep} saves. .git folder on this PC: {size_before} MB -> {size_after} MB."
    ));
}

// ---------------------------------------------------------------- so salvar

pub fn save_only(app: &App) {
    let mine = app.read_lock().is_some_and(|l| text(&l, "host") == app.me);
    if mine {
        let me = &app.me;
        app.save_and_release(Some(tg!(
            "{ICON_CLOSED} **{me}** enviou o mundo da sessão que tinha ficado pendente. Servidor livre para hostear.",
            "{ICON_CLOSED} **{me}** uploaded the world from the session that was pending. The server is free to host."
        )));
    } else if app.ahead() > 0 {
        say(&t!("Enviando o que ficou pendente...", "Uploading what was pending..."));
        if app.push_with_retry() {
            say(&t!("Enviado.", "Uploaded."));
        } else {
            fail(&t!("O envio falhou de novo. Confira a internet e o login do GitHub.", "The upload failed again. Check your internet and your GitHub login."));
        }
    } else {
        say(&t!("Nada pendente para salvar.", "Nothing pending to save."));
    }
}
