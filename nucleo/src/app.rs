//! O estado do programa: caminhos, configuracao do grupo, git e a trava.

use crate::direct::{self, Router};
use crate::out::{fail, line, say};
use crate::{net, sys};
use chrono::{Local, NaiveDateTime, Utc};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const LOCK_NAME: &str = "host.lock.json";
const SIGNAL_FORMAT: &str = "%Y-%m-%d %H:%M:%S";
pub const PROGRAM_REPO: &str = "yuriacs/minecraft-compartilhado";

// Icones das mensagens do Discord
pub const ICON_OPEN: &str = "\u{1F7E2}";
pub const ICON_CLOSED: &str = "\u{1F534}";
pub const ICON_WARN: &str = "\u{26A0}";
pub const ICON_SWAP: &str = "\u{1F501}";

pub struct App {
    pub root: PathBuf,
    pub server_dir: PathBuf,
    pub runtime_dir: PathBuf,
    pub lock_path: PathBuf,
    pub pid_path: PathBuf,
    pub config_path: PathBuf,
    pub parent_pid: Option<u32>,

    pub config: Map<String, Value>,
    pub me: String,
    pub branch: String,
    pub has_remote: bool,
    pub lang: String,

    pub webhook: String,
    pub tunnel_key: String,
    pub tunnel_address: String,
    pub playit_version: String,
    pub server_type: String,
    pub loader_version: String,
    pub memory: String,
    pub autoclose_minutes: u32,
    pub direct_enabled: bool,
    pub program_version: String,
    pub backup_minutes: f64,

    // conexao direta aberta nesta sessao
    pub direct_address: String,
    pub reserve_address: String,
    direct_port: u16,
    router: Option<Router>,
}

/// Texto de um campo do JSON ("" se nao existir).
pub fn text(value: &Value, key: &str) -> String {
    match &value[key] {
        Value::String(s) => s.trim().to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn read_json(path: &Path) -> Option<Value> {
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok()
}

impl App {
    /// Monta os caminhos e escolhe o idioma, sem tocar no git ainda.
    pub fn new(folder: Option<PathBuf>, parent_pid: Option<u32>) -> App {
        let root = folder.unwrap_or_else(default_root);
        let root = std::fs::canonicalize(&root).map(strip_unc).unwrap_or(root);
        let runtime_dir = root.join(".runtime");
        let scripts_config = root.join("scripts").join("config.json");
        let config_path = if scripts_config.is_file() { scripts_config } else { root.join("config.json") };

        // Portugues ou ingles: o escolhido em Ajustes deste PC ou, sem escolha, o do Windows.
        let local = read_json(&runtime_dir.join("local.json")).unwrap_or(Value::Null);
        let mut lang = text(&local, "idioma");
        if lang != "pt" && lang != "en" {
            lang = if windows_language_is_portuguese() { "pt".into() } else { "en".into() };
        }
        crate::out::set_en(lang == "en");
        crate::out::set_group_en(lang == "en");

        App {
            server_dir: root.join("server"),
            lock_path: root.join(LOCK_NAME),
            pid_path: runtime_dir.join("host.pid"),
            runtime_dir,
            config_path,
            root,
            parent_pid,
            config: Map::new(),
            me: String::new(),
            branch: String::new(),
            has_remote: false,
            lang,
            webhook: String::new(),
            tunnel_key: String::new(),
            tunnel_address: String::new(),
            playit_version: "2.0.2".into(),
            server_type: "paper".into(),
            loader_version: String::new(),
            memory: "4G".into(),
            autoclose_minutes: 0,
            direct_enabled: false,
            program_version: String::new(),
            backup_minutes: 20.0,
            direct_address: String::new(),
            reserve_address: String::new(),
            direct_port: 0,
            router: None,
        }
    }

    // ------------------------------------------------------------ git

    fn git_command(&self, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command.arg("-C").arg(&self.root).args(args);
        // Entrada propria e vazia: o git nunca pode herdar a entrada do nucleo,
        // senao trava esperando enquanto o nucleo espera comandos.
        command.stdin(Stdio::null());
        crate::java::hidden(&mut command);
        command
    }

    /// Roda git e devolve a saida; erro se ele falhar.
    pub fn git(&self, args: &[&str]) -> Result<String, String> {
        self.git_env(args, &[])
    }

    pub fn git_env(&self, args: &[&str], env: &[(&str, &str)]) -> Result<String, String> {
        let mut command = self.git_command(args);
        for (key, value) in env {
            command.env(key, value);
        }
        let output = command.output().map_err(|e| e.to_string())?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).trim_end().to_string())
        } else {
            let shown = args.join(" ");
            let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let mut message = t!("O comando 'git {shown}' falhou.", "The command 'git {shown}' failed.");
            if !detail.is_empty() {
                message.push_str(&format!(" ({detail})"));
            }
            Err(message)
        }
    }

    /// Roda git em silencio e diz se deu certo.
    pub fn git_ok(&self, args: &[&str]) -> bool {
        self.git_command(args).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    }

    /// Roda git mostrando a saida dele (usado no envio, para ver o progresso).
    pub fn git_live(&self, args: &[&str]) -> bool {
        self.git_command(args).status().is_ok_and(|s| s.success())
    }

    /// Como `git`, mas encerra o programa se falhar.
    pub fn git_or_fail(&self, args: &[&str]) -> String {
        self.git(args).unwrap_or_else(|error| fail(&error))
    }

    pub fn remote_ref(&self) -> String {
        format!("origin/{}", self.branch)
    }

    pub fn count(&self, range: &str) -> u32 {
        self.git(&["rev-list", "--count", range]).ok().and_then(|n| n.trim().parse().ok()).unwrap_or(0)
    }

    /// Commits deste PC que ainda nao estao no GitHub.
    pub fn ahead(&self) -> u32 {
        if self.has_remote {
            self.count(&format!("{}..HEAD", self.remote_ref()))
        } else {
            0
        }
    }

    /// Commits do GitHub que este PC ainda nao tem.
    pub fn behind(&self) -> u32 {
        if self.has_remote {
            self.count(&format!("HEAD..{}", self.remote_ref()))
        } else {
            0
        }
    }

    pub fn dirty(&self) -> bool {
        self.git(&["status", "--porcelain"]).map(|s| !s.trim().is_empty()).unwrap_or(false)
    }

    pub fn fast_forward(&self) -> bool {
        !self.has_remote || self.git_ok(&["merge", "--ff-only", &self.remote_ref()])
    }

    /// Poe no commit tudo que mudou, relendo o CONTEUDO de cada arquivo do
    /// servidor. O git do Windows normalmente decide o que mudou pela data e
    /// tamanho, que ficam desatualizados enquanto o Minecraft mantem os arquivos
    /// abertos; tirar server/ do indice e desligar o fscache forca a releitura.
    pub fn add_world(&self) -> Result<(), String> {
        self.git(&["rm", "-r", "--cached", "--quiet", "--ignore-unmatch", "server"])?;
        self.git(&["-c", "core.fscache=false", "add", "-A"])?;
        Ok(())
    }

    pub fn nothing_staged(&self) -> bool {
        self.git_ok(&["diff", "--cached", "--quiet"])
    }

    pub fn commit(&self, message: &str) -> Result<(), String> {
        self.git(&["commit", "--quiet", "-m", message]).map(|_| ())
    }

    pub fn push(&self) -> bool {
        self.git_live(&["push", "-u", "origin", &self.branch])
    }

    pub fn push_with_retry(&self) -> bool {
        for attempt in 1..=3 {
            if self.push() {
                return true;
            }
            if attempt < 3 {
                line(&t!(
                    "    Envio falhou (tentativa {attempt} de 3). Tentando de novo em 5s...",
                    "    Upload failed (attempt {attempt} of 3). Trying again in 5s..."
                ));
                std::thread::sleep(std::time::Duration::from_secs(5));
            }
        }
        false
    }

    // ------------------------------------------------------------ preparo

    /// Confere o git, le a configuracao do grupo e traz o estado do GitHub.
    pub fn prepare(&mut self) {
        if crate::java::which("git.exe").is_none() && crate::java::which("git").is_none() {
            fail(&t!(
                "Git não está instalado. Instale em https://git-scm.com/download/win e rode de novo.",
                "Git is not installed. Install it from https://git-scm.com/download/win and run this again."
            ));
        }
        if !self.git_ok(&["rev-parse", "--git-dir"]) {
            fail(&t!(
                "Esta pasta não é um repositório git. Clone o repositório do servidor em vez de baixar o ZIP.",
                "This folder is not a git repository. Clone the server repository instead of downloading the ZIP."
            ));
        }
        if !self.git_ok(&["remote", "get-url", "origin"]) {
            fail(&t!("O repositório não tem um remoto 'origin'.", "The repository has no 'origin' remote."));
        }
        self.load_config();
        self.branch = self.git_or_fail(&["rev-parse", "--abbrev-ref", "HEAD"]);

        self.me = self.git(&["config", "user.name"]).unwrap_or_default().trim().to_string();
        if self.me.is_empty() {
            self.me = if crate::out::gui() {
                std::env::var("USERNAME").unwrap_or_default()
            } else {
                crate::out::ask_text(&t!(
                    "Qual seu nome/nick? (aparece para os outros quando você hosteia)",
                    "What is your name/nickname? (others see it when you host)"
                ))
            };
            if self.me.is_empty() {
                fail(&t!("Preciso de um nome para identificar quem está hosteando.", "I need a name to identify who is hosting."));
            }
            self.git_or_fail(&["config", "user.name", &self.me]);
        }
        if self.git(&["config", "user.email"]).unwrap_or_default().trim().is_empty() {
            let email = format!("{}@users.noreply.github.com", self.me.replace(char::is_whitespace, ""));
            self.git_or_fail(&["config", "user.email", &email]);
        }

        // onde o GitHub estava na ultima vez que este PC olhou
        let remote_ref = format!("refs/remotes/origin/{}", self.branch);
        let old_remote = if self.git_ok(&["rev-parse", "--verify", "--quiet", &remote_ref]) {
            self.git(&["rev-parse", &self.remote_ref()]).ok()
        } else {
            None
        };

        say(&t!("Buscando o estado mais recente no GitHub...", "Fetching the latest state from GitHub..."));
        self.git_or_fail(&["fetch", "origin", "--prune", "--quiet"]);
        self.has_remote = self.git_ok(&["rev-parse", "--verify", "--quiet", &remote_ref]);

        // Quando alguem compacta o historico, o GitHub passa a ter commits
        // diferentes dos deste PC. Se este PC nao tem nada proprio para enviar,
        // basta adotar o historico novo.
        if let (true, Some(old)) = (self.has_remote, old_remote) {
            let new = self.git(&["rev-parse", &self.remote_ref()]).unwrap_or_default();
            let rewritten = new != old && !self.git_ok(&["merge-base", "--is-ancestor", &old, &new]);
            if rewritten {
                let mine = self.read_lock().is_some_and(|l| text(&l, "host") == self.me);
                let nothing_of_mine = self.git_ok(&["merge-base", "--is-ancestor", "HEAD", &old]) && !mine && !self.dirty();
                if nothing_of_mine {
                    self.git_or_fail(&["reset", "--hard", "--quiet", &self.remote_ref()]);
                    say(&t!(
                        "O histórico do mundo foi compactado no GitHub. Este PC foi realinhado.",
                        "The world's history was compacted on GitHub. This PC was realigned."
                    ));
                }
            }
        }
    }

    pub fn load_config(&mut self) {
        let config = read_json(&self.config_path).unwrap_or(Value::Object(Map::new()));
        let config = &config;
        let group_lang = text(config, "idiomaGrupo");
        if group_lang == "pt" || group_lang == "en" {
            crate::out::set_group_en(group_lang == "en");
        }
        self.webhook = text(config, "discordWebhook");
        self.tunnel_key = text(config, "tunelChave");
        self.tunnel_address = text(config, "tunelEndereco");
        let playit = text(config, "playitVersao");
        if !playit.is_empty() {
            self.playit_version = playit;
        }
        let kind = text(config, "tipoServidor").to_lowercase();
        self.server_type = if crate::java::SERVER_TYPES.contains(&kind.as_str()) { kind } else { "paper".into() };
        self.loader_version = text(config, "versaoLoader");
        self.memory = text(config, "memoria");
        if self.memory.is_empty() {
            self.memory = "4G".into();
        }
        self.direct_enabled = config["conexaoDireta"].as_bool().unwrap_or(false);
        if let Some(minutes) = config["backupMinutos"].as_f64() {
            self.backup_minutes = minutes;
        }

        // ajustes deste PC (fora do repositorio)
        let local = read_json(&self.runtime_dir.join("local.json")).unwrap_or(Value::Null);
        let memory = text(&local, "memoria");
        if regex::Regex::new(r"^\d+[MG]$").unwrap().is_match(&memory) {
            self.memory = memory;
        }
        self.autoclose_minutes = local["fecharVazioMinutos"].as_u64().unwrap_or(0) as u32;

        // a versao do programa instalado neste PC (MC_TESTE_VERSAO serve para testes)
        self.program_version = std::env::var("MC_TESTE_VERSAO").unwrap_or_else(|_| env!("CARGO_PKG_VERSION").to_string());
        self.config = config.as_object().cloned().unwrap_or_default();
    }

    pub fn config_text(&self, key: &str) -> String {
        text(&Value::Object(self.config.clone()), key)
    }

    /// Le o config.json de novo (depois de juntar com o GitHub), muda os campos
    /// pedidos e grava.
    pub fn update_config(&self, changes: &[(&str, Value)]) -> Result<(), String> {
        let mut config = read_json(&self.config_path).and_then(|v| v.as_object().cloned()).unwrap_or_default();
        for (key, value) in changes {
            config.insert((*key).to_string(), value.clone());
        }
        let text = serde_json::to_string_pretty(&Value::Object(config)).map_err(|e| e.to_string())? + "\n";
        std::fs::write(&self.config_path, text).map_err(|e| e.to_string())
    }

    pub fn config_relative(&self) -> String {
        self.config_path.strip_prefix(&self.root).unwrap_or(&self.config_path).to_string_lossy().replace('\\', "/")
    }

    // ------------------------------------------------------------ trava

    pub fn read_lock(&self) -> Option<Value> {
        read_json(&self.lock_path)
    }

    /// A trava como esta no GitHub (o que os outros veem).
    pub fn remote_lock(&self) -> Option<Value> {
        let raw = self.git(&["show", &format!("{}:{LOCK_NAME}", self.remote_ref())]).ok()?;
        serde_json::from_str(&raw).ok()
    }

    /// Grava a trava com o "sinal de vida" (hora UTC) atualizado.
    pub fn write_lock(&self, since: &str, address: &str) -> Result<(), String> {
        let mut data = Map::new();
        data.insert("host".into(), Value::String(self.me.clone()));
        data.insert("desde".into(), Value::String(since.into()));
        data.insert("endereco".into(), if address.is_empty() { Value::Null } else { Value::String(address.into()) });
        data.insert("sinalUtc".into(), Value::String(Utc::now().format(SIGNAL_FORMAT).to_string()));
        // segundo endereco, para quando o primeiro (conexao direta) nao funcionar
        if !self.reserve_address.is_empty() {
            data.insert("reserva".into(), Value::String(self.reserve_address.clone()));
        }
        let text = serde_json::to_string_pretty(&Value::Object(data)).map_err(|e| e.to_string())? + "\n";
        std::fs::write(&self.lock_path, text).map_err(|e| e.to_string())
    }

    /// Ha quantos minutos o host deu o ultimo sinal.
    pub fn signal_age(lock: &Value) -> Option<i64> {
        let when = NaiveDateTime::parse_from_str(&text(lock, "sinalUtc"), SIGNAL_FORMAT).ok()?.and_utc();
        Some((Utc::now() - when).num_minutes().max(0))
    }

    /// Sem sinal por mais de dois intervalos de backup: o host provavelmente caiu.
    pub fn signal_stale(&self, lock: &Value) -> bool {
        match App::signal_age(lock) {
            Some(age) if self.backup_minutes > 0.0 => age as f64 > self.backup_minutes * 2.0 + 5.0,
            _ => false,
        }
    }

    pub fn show_lock(&self, lock: &Value) {
        let (host, since, address, reserve) = (text(lock, "host"), text(lock, "desde"), text(lock, "endereco"), text(lock, "reserva"));
        line(&format!("    Host:   {host}"));
        line(&t!("    Desde:  {since}", "    Since:  {since}"));
        if !address.is_empty() {
            line(&t!("    Entrar: {address}", "    Join:   {address}"));
        }
        if !reserve.is_empty() {
            line(&t!("    Se não conectar, tente: {reserve}", "    If that doesn't connect, try: {reserve}"));
        }
        if let Some(age) = App::signal_age(lock) {
            if self.signal_stale(lock) {
                line(&t!(
                    "    Sinal:  há {age} min  <-- sem sinal há muito tempo, o host pode ter caído",
                    "    Signal: {age} min ago  <-- no signal for a long time, the host may have dropped"
                ));
            } else {
                line(&t!("    Sinal:  há {age} min", "    Signal: {age} min ago"));
            }
        }
    }

    // ------------------------------------------------------------ salvar

    /// Tira a trava, commita o mundo e envia. `closed`, se houver, e o aviso que
    /// vai para o Discord quando o envio da certo.
    pub fn save_and_release(&self, closed: Option<String>) -> bool {
        crate::out::emit("STATE@@saving");
        say(&t!("Salvando o mundo no GitHub...", "Saving the world to GitHub..."));
        let _ = std::fs::remove_file(&self.lock_path);
        let prepared = self.add_world().and_then(|_| {
            if self.nothing_staged() {
                return Ok(());
            }
            let stamp = Local::now().format("%Y-%m-%d %H:%M");
            self.commit(&format!("Mundo salvo por {} ({stamp})", self.me))
        });
        if let Err(error) = prepared {
            line(&error);
        }
        if self.push_with_retry() {
            say(&t!(
                "Mundo salvo e trava liberada. Outra pessoa já pode hostear.",
                "World saved and lock released. Someone else can host now."
            ));
            if let Some(message) = closed {
                self.discord(&message);
            }
            return true;
        }
        if closed.is_some() {
            let me = &self.me;
            self.discord(&tg!(
                "{ICON_WARN} **{me}** fechou o servidor, mas o mundo ainda não foi enviado ao GitHub. Não assumam o servidor até isso ser resolvido.",
                "{ICON_WARN} **{me}** closed the server, but the world hasn't been uploaded to GitHub yet. Don't take over the server until this is sorted out."
            ));
        }
        line("");
        line(&t!("!!! O MUNDO NÃO FOI ENVIADO PARA O GITHUB !!!", "!!! THE WORLD WAS NOT UPLOADED TO GITHUB !!!"));
        line(&t!(
            "Seu progresso está salvo só neste PC e a trava continua no seu nome.",
            "Your progress is saved only on this PC and the lock is still in your name."
        ));
        line(&t!(
            "Confira a internet e use \"Enviar mundo agora\" antes de qualquer outra pessoa hostear.",
            "Check your internet and use \"Upload world now\" before anyone else hosts."
        ));
        false
    }

    /// As tarefas de manutencao criam commits proprios. Com o servidor aberto
    /// eles atropelariam os backups do host, e com algo pendente neste PC se
    /// misturariam a ele; por isso exigem tudo parado.
    pub fn assert_idle(&self, what: &str) {
        if self.remote_lock().is_some() {
            fail(&t!("O servidor está aberto. Espere fechar para {what}.", "The server is open. Wait for it to close to {what}."));
        }
        if self.read_lock().is_some() || self.ahead() > 0 || self.dirty() {
            fail(&t!(
                "Este PC tem uma sessão ou alterações que ainda não foram enviadas. Envie o mundo primeiro.",
                "This PC has a session or changes that haven't been uploaded yet. Upload the world first."
            ));
        }
        if !self.fast_forward() {
            fail(&t!("Seu repositório local divergiu do GitHub.", "Your local repository has diverged from GitHub."));
        }
    }

    /// Grava o config.json mudado, faz o commit e envia; desfaz se nao conseguir.
    /// Devolve `false` quando nada mudou.
    pub fn commit_config(&self, message: &str) -> bool {
        self.git_or_fail(&["add", &self.config_relative()]);
        if self.nothing_staged() {
            return false;
        }
        self.commit(message).unwrap_or_else(|e| fail(&e));
        if !self.push_with_retry() {
            let _ = self.git(&["reset", "--hard", "--quiet", "HEAD~1"]);
            fail(&t!(
                "Não consegui enviar a configuração para o GitHub. Nada foi alterado.",
                "Couldn't upload the settings to GitHub. Nothing was changed."
            ));
        }
        true
    }

    // ------------------------------------------------------------ esta sessao neste PC

    /// Ha uma sessao de host aberta neste PC (em outra janela)?
    pub fn local_session_running(&self) -> bool {
        let Ok(saved) = std::fs::read_to_string(&self.pid_path) else { return false };
        let mut parts = saved.trim().split('|');
        let (Some(pid), Some(started)) = (parts.next().and_then(|p| p.parse().ok()), parts.next()) else { return false };
        sys::process_started(pid).is_some_and(|s| s.to_string() == started)
    }

    pub fn write_pid(&self) {
        let pid = std::process::id();
        let started = sys::process_started(pid).unwrap_or(0);
        let _ = std::fs::create_dir_all(&self.runtime_dir);
        let _ = std::fs::write(&self.pid_path, format!("{pid}|{started}"));
    }

    pub fn remove_pid(&self) {
        let _ = std::fs::remove_file(&self.pid_path);
    }

    // ------------------------------------------------------------ enderecos

    pub fn server_port(&self) -> u16 {
        let properties = std::fs::read_to_string(self.server_dir.join("server.properties")).unwrap_or_default();
        properties
            .lines()
            .find_map(|l| l.trim().strip_prefix("server-port=").and_then(|p| p.trim().parse().ok()))
            .unwrap_or(25565)
    }

    /// Endereco que os amigos usam para entrar: o da conexao direta, o do tunel
    /// ou o IP do Radmin deste PC. Vazio quando nao da para saber.
    pub fn join_address(&self) -> String {
        if !self.direct_address.is_empty() {
            return self.direct_address.clone();
        }
        if !self.tunnel_key.is_empty() {
            return self.tunnel_address.clone();
        }
        sys::radmin_ip().map(|ip| format!("{ip}:{}", self.server_port())).unwrap_or_default()
    }

    pub fn whitelist_off(&self) -> bool {
        std::fs::read_to_string(self.server_dir.join("server.properties"))
            .unwrap_or_default()
            .lines()
            .any(|l| l.trim() == "white-list=false")
    }

    /// Tenta abrir a porta do servidor no roteador deste PC.
    pub fn open_direct(&mut self) {
        self.direct_address.clear();
        self.reserve_address.clear();
        if !self.direct_enabled {
            return;
        }
        say(&t!("Tentando a conexão direta (abrir a porta no roteador)...", "Trying the direct connection (opening the port on the router)..."));
        let port = self.server_port();
        let attempt = (|| -> Result<String, String> {
            let local = sys::lan_ip().ok_or_else(|| t!("Não achei o endereço deste PC na rede local.", "Couldn't find this PC's address on the local network."))?;
            let router = direct::find_router(local).ok_or_else(|| {
                t!(
                    "O roteador não respondeu: ele não aceita abrir portas automaticamente (UPnP desligado ou não suportado).",
                    "The router didn't respond: it doesn't accept opening ports automatically (UPnP off or not supported)."
                )
            })?;
            let external = direct::add_port(&router, port, local)?;
            self.router = Some(router);
            self.direct_port = port;
            if !sys::is_public_ip(&external) {
                return Err(t!(
                    "O roteador abriu a porta, mas o IP dele ({external}) não é alcançável de fora: a operadora compartilha o IP entre vários clientes (CGNAT).",
                    "The router opened the port, but its IP ({external}) can't be reached from outside: the ISP shares the IP among several customers (CGNAT)."
                ));
            }
            Ok(external)
        })();
        match attempt {
            Ok(external) => {
                self.direct_address = if port == 25565 { external } else { format!("{external}:{port}") };
                if !self.tunnel_key.is_empty() && !self.tunnel_address.is_empty() {
                    self.reserve_address = self.tunnel_address.clone();
                }
                let shown = &self.direct_address;
                line(&t!("    Porta aberta no roteador. Endereço direto: {shown}", "    Port opened on the router. Direct address: {shown}"));
            }
            Err(reason) => {
                self.close_direct();
                line(&t!("    Sem conexão direta. {reason}", "    No direct connection. {reason}"));
                if self.tunnel_key.is_empty() {
                    line(&t!("    Sigo pelo Radmin.", "    Continuing through Radmin."));
                } else {
                    line(&t!("    Sigo pelo túnel.", "    Continuing through the tunnel."));
                }
            }
        }
    }

    pub fn close_direct(&mut self) {
        if let (Some(router), true) = (&self.router, self.direct_port > 0) {
            direct::remove_port(router, self.direct_port);
        }
        self.router = None;
        self.direct_port = 0;
    }

    // ------------------------------------------------------------ outros

    pub fn discord(&self, message: &str) -> bool {
        net::discord(&self.webhook, message)
    }

    /// Ha uma versao mais nova do programa publicada? Consulta o GitHub no
    /// maximo uma vez a cada 6 horas (o resultado fica guardado).
    pub fn newer_program_version(&self) -> String {
        if self.program_version.is_empty() {
            return String::new();
        }
        let cache = self.runtime_dir.join("versao-check.json");
        let mut latest = read_json(&cache).map(|c| text(&c, "ultima")).unwrap_or_default();
        let fresh = std::fs::metadata(&cache)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| m.elapsed().ok())
            .is_some_and(|age| age.as_secs() < 6 * 3600);
        if !fresh {
            if let Ok(release) = net::get_json(&format!("https://api.github.com/repos/{PROGRAM_REPO}/releases/latest"), 8) {
                latest = text(&release, "tag_name").trim_start_matches('v').to_string();
                let _ = std::fs::create_dir_all(&self.runtime_dir);
                let _ = std::fs::write(&cache, serde_json::json!({ "ultima": latest }).to_string());
            }
        }
        if version_newer(&latest, &self.program_version) {
            latest
        } else {
            String::new()
        }
    }

    pub fn git_folder_mb(&self) -> f64 {
        (sys::folder_size(&self.root.join(".git")) as f64 / 1_048_576.0 * 10.0).round() / 10.0
    }
}

/// "1.10.0" e mais nova que "1.9.2"?
pub fn version_newer(candidate: &str, current: &str) -> bool {
    let parse = |v: &str| -> Option<Vec<u64>> { v.split('.').map(|p| p.trim().parse().ok()).collect() };
    match (parse(candidate), parse(current)) {
        (Some(a), Some(b)) if !candidate.is_empty() => a > b,
        _ => false,
    }
}

/// Pasta do grupo quando nenhuma e informada: se o programa esta em
/// <grupo>\scripts, e o <grupo>; senao, a pasta atual.
fn default_root() -> PathBuf {
    if let Some(folder) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        if folder.file_name().is_some_and(|n| n.eq_ignore_ascii_case("scripts")) {
            if let Some(parent) = folder.parent() {
                return parent.to_path_buf();
            }
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// O canonicalize do Windows devolve caminhos "\\?\C:\...", que o git nao entende.
fn strip_unc(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => path,
    }
}

fn windows_language_is_portuguese() -> bool {
    #[cfg(windows)]
    unsafe {
        extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        // os 10 bits de baixo sao o idioma principal; 0x16 e portugues
        (GetUserDefaultUILanguage() & 0x3ff) == 0x16
    }
    #[cfg(not(windows))]
    {
        std::env::var("LANG").unwrap_or_default().starts_with("pt")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(version_newer("1.10.0", "1.9.2"));
        assert!(version_newer("1.3.1", "1.3.0"));
        assert!(!version_newer("1.3.0", "1.3.0"));
        assert!(!version_newer("", "1.3.0"));
        assert!(!version_newer("1.2.0", "1.3.0"));
    }
}
