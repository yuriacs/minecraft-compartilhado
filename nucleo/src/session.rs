//! Hostear: pega a trava, abre o servidor, faz os backups automaticos e, ao
//! fechar, envia o mundo e libera a vez.

use crate::app::{text, App, ICON_CLOSED, ICON_OPEN, ICON_SWAP, LOCK_NAME};
use crate::out::{confirm, emit, fail, gui, line, say, try_line, Pending};
use crate::{java, sys, tunnel};
use chrono::Local;
use regex::Regex;
use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

// ---------------------------------------------------------------- reservar o servidor

pub fn host(app: &mut App, force: bool) {
    let mut resume = false;
    let mut took_over_from: Option<String> = None;

    if let Some(lock) = app.read_lock().filter(|l| text(l, "host") == app.me) {
        // Minha ultima sessao nao fechou direito (janela fechada, PC desligou...).
        if app.behind() > 0 {
            say(&t!(
                "Sua última sessão não foi salva e outra pessoa já hosteou depois.",
                "Your last session wasn't saved and someone else has hosted since."
            ));
            line(&t!(
                "    O progresso que ficou só no seu PC precisa ser descartado para continuar.",
                "    The progress left only on your PC has to be discarded to continue."
            ));
            if !confirm(&t!("    Descartar e usar a versão do GitHub?", "    Discard it and use the version on GitHub?"), "descartar-superada") {
                std::process::exit(1);
            }
            app.git_or_fail(&["reset", "--hard", "--quiet", &app.remote_ref()]);
            app.git_or_fail(&["clean", "-fd", "--quiet"]);
        } else {
            say(&t!(
                "Sua última sessão não fechou direito. Continuando de onde parou neste PC.",
                "Your last session didn't close properly. Continuing from where it stopped on this PC."
            ));
            resume = true;
            // renova o sinal de vida (e o endereco) para os outros verem que este PC voltou
            app.open_direct();
            let mut address = app.join_address();
            if address.is_empty() {
                address = text(&lock, "endereco");
            }
            let renewed = app
                .write_lock(&text(&lock, "desde"), &address)
                .and_then(|_| app.add_world())
                .and_then(|_| app.commit(&format!("{} voltou a hostear", app.me)));
            if renewed.is_err() || !app.push_with_retry() {
                app.close_direct();
                fail(&t!("Não consegui enviar para o GitHub. Confira a internet e tente de novo.", "Couldn't upload to GitHub. Check your internet and try again."));
            }
        }
    }

    if !resume {
        if app.dirty() {
            say(&t!("Existem alterações neste PC que não estão no GitHub:", "There are changes on this PC that aren't on GitHub:"));
            for entry in app.git(&["status", "--short"]).unwrap_or_default().lines().take(15) {
                line(&format!("    {entry}"));
            }
            if !confirm(&t!("    Descartar essas alterações e usar a versão do GitHub?", "    Discard these changes and use the version on GitHub?"), "descartar-local") {
                std::process::exit(1);
            }
            app.git_or_fail(&["reset", "--hard", "--quiet"]);
            app.git_or_fail(&["clean", "-fd", "--quiet"]);
        }
        if !app.fast_forward() {
            let branch = &app.branch;
            fail(&t!(
                "Seu repositório local divergiu do GitHub. Se este PC não tem progresso próprio para enviar, rode nesta pasta: git reset --hard origin/{branch}",
                "Your local repository has diverged from GitHub. If this PC has no progress of its own to upload, run in this folder: git reset --hard origin/{branch}"
            ));
        }

        if let Some(lock) = app.read_lock().filter(|l| text(l, "host") != app.me) {
            say(&t!("O servidor já está sendo hosteado:", "The server is already being hosted:"));
            app.show_lock(&lock);
            if !force {
                line("");
                line(&t!("    Entre no endereço acima para jogar.", "    Join the address above to play."));
                line(&t!(
                    "    Se essa pessoa caiu e não vai voltar, use \"Assumir o servidor\".",
                    "    If that person dropped and is not coming back, use \"Take over the server\"."
                ));
                std::process::exit(0);
            }
            let other = text(&lock, "host");
            line("");
            line(&t!(
                "    Assumir vai usar o último backup. O que {other} jogou depois dele será perdido.",
                "    Taking over uses the latest backup. Whatever {other} played after it will be lost."
            ));
            if !confirm(&t!("    Assumir mesmo assim?", "    Take over anyway?"), &format!("assumir@@{other}")) {
                std::process::exit(1);
            }
            took_over_from = Some(other);
        }

        // Pega a trava. O envio e o que decide: se duas pessoas tentarem ao
        // mesmo tempo, o GitHub aceita so o primeiro.
        app.open_direct();
        let address = app.join_address();
        let since = Local::now().format("%Y-%m-%d %H:%M").to_string();
        let reserved = app
            .write_lock(&since, &address)
            .and_then(|_| app.git(&["add", LOCK_NAME]))
            .and_then(|_| app.commit(&format!("{} comecou a hostear", app.me)));
        if let Err(error) = reserved {
            app.close_direct();
            fail(&error);
        }
        say(&t!("Reservando o servidor...", "Reserving the server..."));
        if !app.push() {
            let before = if app.has_remote { app.git(&["rev-parse", &app.remote_ref()]).ok() } else { None };
            app.git_ok(&["fetch", "origin", "--quiet"]);
            let after = if app.git_ok(&["rev-parse", "--verify", "--quiet", &format!("refs/remotes/origin/{}", app.branch)]) {
                app.git(&["rev-parse", &app.remote_ref()]).ok()
            } else {
                None
            };
            if after.is_some() && after != before {
                let _ = app.git(&["reset", "--hard", "--quiet", &app.remote_ref()]);
                say(&t!("Outra pessoa começou a hostear no mesmo instante:", "Someone else started hosting at the same moment:"));
                if let Some(other) = app.read_lock() {
                    app.show_lock(&other);
                }
                app.close_direct();
                std::process::exit(0);
            }
            let _ = app.git(&["reset", "--hard", "--quiet", "HEAD~1"]);
            app.close_direct();
            fail(&t!(
                "Não consegui enviar para o GitHub. Confira a internet, o login e se você tem permissão de escrita no repositório.",
                "Couldn't upload to GitHub. Check your internet, your login and whether you have write access to the repository."
            ));
        }
        if let Some(other) = took_over_from {
            let me = &app.me;
            app.discord(&tg!(
                "{ICON_SWAP} **{me}** assumiu o servidor que estava com **{other}**, a partir do último backup.",
                "{ICON_SWAP} **{me}** took over the server from **{other}**, starting from the latest backup."
            ));
        }
    }

    let mut session = Session::default();
    if let Err(error) = run_server(app, &mut session) {
        line("");
        line(&format!("{}: {error}", if crate::out::en() { "ERROR" } else { "ERRO" }));
    }
    finish(app, session);
}

#[derive(Default)]
struct Session {
    server: Option<Child>,
    tunnel: Option<Child>,
    autoclosing: bool,
    announced: bool,
}

// ---------------------------------------------------------------- servidor

fn accept_eula(app: &App) -> bool {
    let eula = app.server_dir.join("eula.txt");
    let accepted = Regex::new(r"eula\s*=\s*true").unwrap();
    if accepted.is_match(&std::fs::read_to_string(&eula).unwrap_or_default()) {
        return true;
    }
    say(&t!("Licença do Minecraft (EULA)", "Minecraft license (EULA)"));
    line(&t!("    Para rodar o servidor é preciso aceitar a EULA da Mojang:", "    To run the server you need to accept Mojang's EULA:"));
    line("    https://aka.ms/MinecraftEULA");
    if !confirm(&t!("    Você leu e aceita a EULA?", "    Have you read and do you accept the EULA?"), "eula") {
        return false;
    }
    std::fs::write(&eula, "eula=true\n").is_ok()
}

/// Le o que o servidor escreveu no log desde `offset`.
fn read_log_since(path: &Path, offset: &mut u64) -> String {
    let Ok(mut file) = std::fs::File::open(path) else { return String::new() };
    let length = file.metadata().map(|m| m.len()).unwrap_or(0);
    if *offset > length {
        *offset = 0; // o log foi trocado (virou o dia)
    }
    let mut bytes = Vec::new();
    if file.seek(SeekFrom::Start(*offset)).is_ok() && file.read_to_end(&mut bytes).is_ok() {
        *offset += bytes.len() as u64;
    }
    String::from_utf8_lossy(&bytes).to_string()
}

fn log_contains(path: &Path, offset: u64, needle: &str) -> bool {
    let mut offset = offset;
    read_log_since(path, &mut offset).contains(needle)
}

/// O servidor terminou de carregar? Ele escreve "Done (12.3s)!" no log quando
/// fica pronto. A data do arquivo descarta o log que sobrou da sessao anterior.
fn server_ready(log: &Path, started: SystemTime) -> bool {
    let fresh = std::fs::metadata(log).and_then(|m| m.modified()).is_ok_and(|m| m + Duration::from_secs(2) >= started);
    fresh && log_contains(log, 0, "]: Done (")
}

fn send(server: &mut Child, command: &str) {
    if let Some(input) = server.stdin.as_mut() {
        let _ = input.write_all(format!("{command}\n").as_bytes());
        let _ = input.flush();
    }
}

/// Backup com o servidor aberto: pausa o autosave, manda gravar tudo, faz o
/// commit com os arquivos parados e so entao religa o autosave e envia.
fn backup(app: &App, server: &mut Child) {
    say(&t!("Backup automático: gravando o mundo...", "Automatic backup: saving the world..."));
    let log = app.server_dir.join("logs").join("latest.log");
    let offset = std::fs::metadata(&log).map(|m| m.len()).unwrap_or(0);
    send(server, "save-off");
    send(server, "save-all flush");
    let deadline = Instant::now() + Duration::from_secs(90);
    let mut saved = false;
    while Instant::now() < deadline && server.try_wait().ok().flatten().is_none() {
        std::thread::sleep(Duration::from_millis(500));
        if log_contains(&log, offset, "Saved the game") {
            saved = true;
            break;
        }
    }
    let committed = saved
        && app
            .read_lock()
            .map(|lock| app.write_lock(&text(&lock, "desde"), &text(&lock, "endereco")))
            .unwrap_or(Ok(()))
            .and_then(|_| app.add_world())
            .and_then(|_| app.commit(&format!("Backup automatico ({}, {})", app.me, Local::now().format("%H:%M"))))
            .is_ok();
    if server.try_wait().ok().flatten().is_none() {
        send(server, "save-on");
    }
    if !committed {
        line(&t!(
            "    O servidor não confirmou a gravação. Tento de novo no próximo backup.",
            "    The server didn't confirm the save. I'll try again at the next backup."
        ));
        return;
    }
    if app.push() {
        line(&t!("    Backup enviado.", "    Backup uploaded."));
        return;
    }
    // O envio falhou: internet fora, ou alguem assumiu o servidor achando que este PC caiu.
    app.git_ok(&["fetch", "origin", "--quiet"]);
    if app.behind() > 0 {
        line(&t!(
            "    !!! OUTRA PESSOA ASSUMIU O SERVIDOR. O que for jogado aqui NÃO será salvo. !!!",
            "    !!! SOMEONE ELSE TOOK OVER THE SERVER. Whatever is played here will NOT be saved. !!!"
        ));
        line(&t!("    Feche este servidor (stop) e entrem no servidor dela.", "    Close this server (stop) and join theirs."));
    } else {
        line(&t!(
            "    Não consegui enviar o backup (sem internet?). Tento de novo no próximo.",
            "    Couldn't upload the backup (no internet?). I'll try again at the next one."
        ));
    }
}

/// Ctrl+C no console: o nucleo ignora e deixa o Minecraft (que recebe o mesmo
/// sinal) fechar gravando o mundo; depois o nucleo envia o mundo normalmente.
fn ignore_ctrl_c() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
        unsafe extern "system" fn handler(_kind: u32) -> i32 {
            1
        }
        SetConsoleCtrlHandler(Some(handler), 1);
    }
}

fn server_arguments(app: &App, java: &Path) -> Result<Vec<String>, String> {
    let version = app.config_text("versaoMinecraft");
    let split = |text: String| -> Vec<String> { text.split_whitespace().map(|p| p.trim_matches('"').to_string()).collect() };
    Ok(match app.server_type.as_str() {
        "fabric" => vec!["-jar".into(), java::fabric_jar(&version, &app.loader_version, &app.server_dir)?, "nogui".into()],
        "neoforge" | "forge" => split(java::install_modded(&app.server_type, &version, &app.loader_version, java, &app.runtime_dir, &app.server_dir)?),
        // terminal.jline=false: o Paper le comandos como texto simples, porque
        // quem entrega os comandos a ele e este programa.
        _ => vec!["-Dterminal.jline=false".into(), "-jar".into(), java::paper_jar(&version, &app.server_dir)?, "nogui".into()],
    })
}

fn run_server(app: &mut App, session: &mut Session) -> Result<(), String> {
    std::fs::create_dir_all(&app.server_dir).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&app.runtime_dir).map_err(|e| e.to_string())?;
    app.write_pid();
    if !accept_eula(app) {
        say(&t!("EULA não aceita. O servidor não foi iniciado.", "EULA not accepted. The server was not started."));
        return Ok(());
    }
    let required = app.config.get("javaVersao").and_then(|v| v.as_u64()).unwrap_or(21) as u32;
    let java = java::get_java(required, &app.runtime_dir)?;
    let server_args = server_arguments(app, &java)?;

    say(&t!("Servidor iniciando!", "Server starting!"));
    if !app.tunnel_key.is_empty() {
        session.tunnel = tunnel::start(&app.runtime_dir, &app.playit_version, &app.tunnel_key);
    }
    let shown = app.join_address();
    let reserve = if !app.direct_address.is_empty() && session.tunnel.is_some() { app.tunnel_address.clone() } else { String::new() };
    if !app.tunnel_key.is_empty() && session.tunnel.is_none() && app.direct_address.is_empty() {
        // o tunel nao subiu; o aviso acima ja explicou
    } else if !shown.is_empty() {
        line(&t!("    Seus amigos entram em: {shown}", "    Your friends join at: {shown}"));
        if !reserve.is_empty() {
            line(&t!(
                "    Se algum deles não conseguir conectar, o endereço reserva é: {reserve}",
                "    If any of them can't connect, the backup address is: {reserve}"
            ));
        }
    } else if !app.tunnel_key.is_empty() {
        line(&t!(
            "    O túnel está ligado, mas falta o endereço dele. Crie o túnel de Minecraft Java no site do playit",
            "    The tunnel is on, but its address is missing. Create the Minecraft Java tunnel on the playit site"
        ));
        line(&t!(
            "    e, depois de fechar o servidor, preencha o endereço em Opções > Conexão por túnel.",
            "    and, after closing the server, fill in the address in Options > Tunnel connection."
        ));
    } else {
        line(&t!(
            "    Radmin VPN não encontrado neste PC. Abra o Radmin e entre na rede do grupo.",
            "    Radmin VPN wasn't found on this PC. Open Radmin and join the group's network."
        ));
    }
    if (!app.tunnel_key.is_empty() || !app.direct_address.is_empty()) && app.whitelist_off() {
        line(&t!(
            "    ATENÇÃO: o servidor fica aberto para a internet e a whitelist está desligada.",
            "    WARNING: the server is open to the internet and the whitelist is off."
        ));
        line(&t!(
            "    Ligue \"Só entra quem está na whitelist\" para só o seu grupo conseguir entrar.",
            "    Turn on \"Only whitelisted players can join\" so only your group can join."
        ));
    }
    line(&t!(
        "    Para fechar e salvar: digite  stop  e aperte Enter. NÃO feche a janela no X.",
        "    To close and save: type  stop  and press Enter. DON'T close the window with the X."
    ));
    line("");

    let memory = &app.memory;
    let mut arguments = vec![format!("-Xms{memory}"), format!("-Xmx{memory}")];
    // opcoes de Java recomendadas pelo Paper para essa versao (desempenho)
    arguments.extend(java::recommended_flags(&app.config_text("versaoMinecraft")));
    if gui() {
        arguments.extend(["-Dstdout.encoding=UTF-8".into(), "-Dstderr.encoding=UTF-8".into()]);
    }
    arguments.extend(server_args);
    emit(&format!("STATE@@running@@{shown}@@{reserve}"));

    // A entrada do servidor passa por este programa: assim ele repassa o que
    // voce digita (ou o que a janela manda) e tambem manda os comandos do
    // backup automatico. A saida do servidor vai direto para a tela.
    ignore_ctrl_c();
    let started = SystemTime::now();
    let server = Command::new(&java)
        .args(&arguments)
        .current_dir(&app.server_dir)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    session.server = Some(server);
    let server = session.server.as_mut().unwrap();
    sys::keep_awake(true);

    let log = app.server_dir.join("logs").join("latest.log");
    let joined = Regex::new(r"\]: (\S+) joined the game\s*$").unwrap();
    let left = Regex::new(r"\]: (\S+) left the game\s*$").unwrap();
    let mut queued: Vec<String> = Vec::new();
    let mut ready = false;
    let mut next_backup = Instant::now();
    let mut orphan_deadline: Option<Instant> = None;
    let mut online: HashSet<String> = HashSet::new();
    let mut log_offset = 0u64;
    let mut empty_since: Option<Instant> = None;
    let mut ticks: u64 = 0;
    let backup_every = Duration::from_secs_f64((app.backup_minutes * 60.0).max(0.0));

    loop {
        if server.try_wait().ok().flatten().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
        ticks += 1;

        // O servidor rejeita (e perde) qualquer comando que chegue antes de ele
        // terminar de carregar, inclusive "stop". Por isso os comandos ficam na
        // fila ate ele estar pronto, e o relogio do backup so comeca ai.
        if !ready && ticks % 4 == 0 && server_ready(&log, started) {
            ready = true;
            next_backup = Instant::now() + backup_every;
            log_offset = std::fs::metadata(&log).map(|m| m.len()).unwrap_or(0);
            empty_since = Some(Instant::now());
            let minutes = app.autoclose_minutes;
            if minutes > 0 {
                line(&t!(
                    "    O servidor fecha sozinho se ficar {minutes} minutos sem ninguém online.",
                    "    The server closes by itself after {minutes} minutes with nobody online."
                ));
            }
            let me = &app.me;
            let place = if shown.is_empty() {
                tg!("Peçam o endereço para **{me}**.", "Ask **{me}** for the address.")
            } else if reserve.is_empty() {
                tg!("Entrem por: `{shown}`", "Join at: `{shown}`")
            } else {
                tg!("Entrem por: `{shown}` (se não conectar: `{reserve}`)", "Join at: `{shown}` (if that doesn't connect: `{reserve}`)")
            };
            app.discord(&tg!("{ICON_OPEN} **{me}** abriu o servidor de Minecraft! {place}", "{ICON_OPEN} **{me}** opened the Minecraft server! {place}"));
            session.announced = true;
        }

        // recolhe as linhas ja digitadas (ou mandadas pela janela)
        loop {
            match try_line() {
                Pending::Line(text) => queued.push(text),
                Pending::Nothing | Pending::Closed => break,
            }
        }

        // Se a janela morreu, ninguem mais consegue mandar "stop": fecha o
        // servidor para nao ficar um processo escondido segurando a trava.
        if let Some(parent) = app.parent_pid {
            if ticks % 8 == 0 && !sys::process_alive(parent) {
                match orphan_deadline {
                    None => {
                        queued.push("stop".into());
                        orphan_deadline = Some(Instant::now() + Duration::from_secs(300));
                    }
                    Some(deadline) if Instant::now() > deadline => {
                        let _ = server.kill();
                    }
                    _ => {}
                }
            }
        }

        // Acompanha quem entra e sai pelo log do servidor, para fechar sozinho
        // quando ele fica vazio por muito tempo (se a pessoa pediu isso).
        if ready && app.autoclose_minutes > 0 && !session.autoclosing && ticks % 20 == 0 {
            for entry in read_log_since(&log, &mut log_offset).lines() {
                if let Some(found) = joined.captures(entry) {
                    online.insert(found[1].to_string());
                } else if let Some(found) = left.captures(entry) {
                    online.remove(&found[1]);
                }
            }
            if !online.is_empty() {
                empty_since = None;
            } else if let Some(since) = empty_since {
                if since.elapsed() >= Duration::from_secs(app.autoclose_minutes as u64 * 60) {
                    let minutes = app.autoclose_minutes;
                    line("");
                    line(&t!(
                        "==> Ninguém online há {minutes} minutos. Fechando e salvando o servidor...",
                        "==> Nobody online for {minutes} minutes. Closing and saving the server..."
                    ));
                    session.autoclosing = true;
                    queued.push("stop".into());
                }
            } else {
                empty_since = Some(Instant::now());
            }
        }

        if ready && !queued.is_empty() {
            for command in queued.drain(..) {
                send(server, &command);
            }
        }

        if ready && app.backup_minutes > 0.0 && orphan_deadline.is_none() && Instant::now() >= next_backup {
            backup(app, server);
            next_backup = Instant::now() + backup_every;
        }
    }
    Ok(())
}

/// Depois do servidor fechar (ou de um erro): espera ele gravar, desliga o
/// tunel e a porta, e envia o mundo.
fn finish(app: &mut App, mut session: Session) {
    if let Some(server) = session.server.as_mut() {
        if server.try_wait().ok().flatten().is_none() {
            line(&t!("Esperando o servidor terminar de gravar o mundo...", "Waiting for the server to finish saving the world..."));
            let deadline = Instant::now() + Duration::from_secs(120);
            while Instant::now() < deadline && server.try_wait().ok().flatten().is_none() {
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    }
    app.remove_pid();
    if !app.tunnel_key.is_empty() {
        tunnel::stop(session.tunnel.take());
    }
    app.close_direct();
    sys::keep_awake(false);
    let me = app.me.clone();
    let closed = session.announced.then(|| {
        if session.autoclosing {
            tg!(
                "{ICON_CLOSED} O servidor de **{me}** fechou sozinho por ficar vazio. Mundo salvo; quem quiser já pode hostear.",
                "{ICON_CLOSED} **{me}**'s server closed by itself because it was empty. World saved; anyone who wants can host now."
            )
        } else {
            tg!(
                "{ICON_CLOSED} **{me}** fechou o servidor. Mundo salvo; quem quiser já pode hostear.",
                "{ICON_CLOSED} **{me}** closed the server. World saved; anyone who wants can host now."
            )
        }
    });
    app.save_and_release(closed);
}
