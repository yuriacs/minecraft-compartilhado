//! Minecraft Compartilhado: servidor de Minecraft hosteado em rodizio, com o
//! mundo guardado num repositorio do GitHub.
//!
//! Este e o nucleo, que faz todo o trabalho: reservar o servidor (a trava),
//! abrir o Minecraft, fazer os backups, enviar o mundo e as tarefas de
//! manutencao. Ele aceita os mesmos comandos do antigo nucleo em PowerShell, para a
//! janela do programa poder usar um ou outro sem mudar nada.
//!
//! Uso: mcc [--pasta <pasta do grupo>] [-Gui] [-ParentPid N] [modo]
//! Modos: -Status, -Force, -SaveOnly, -SyncOnly, -ListSaves, -ListVersions,
//!        -UpdateProgram, -SetTunnel, -SetWebhook <url|off|ask>,
//!        -SetDirect <on|off>, -SetServer <tipo|versao[|mundo-novo[|loader]]>,
//!        -SaveChanges <mensagem>, -Restore <commit>, -Prune <N>,
//!        -InspectPack <arquivo>, -ImportPack <arquivo|tipo|versao|loader[|mundo-novo]>
//! Sem modo: hosteia.

#[macro_use]
mod out;
mod app;
mod direct;
mod java;
mod maint;
mod net;
mod pack;
mod session;
mod sys;
mod tunnel;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

const VALUE_FLAGS: [&str; 10] = [
    "setwebhook", "restore", "prune", "setserver", "savechanges", "setdirect", "inspectpack", "importpack", "parentpid", "pasta",
];

struct Args {
    flags: HashSet<String>,
    values: HashMap<String, String>,
}

impl Args {
    /// Aceita o estilo do PowerShell (-Status, -SetServer "x") e --pasta.
    fn parse() -> Args {
        let mut flags = HashSet::new();
        let mut values = HashMap::new();
        let mut items = std::env::args().skip(1);
        while let Some(item) = items.next() {
            let key = item.trim_start_matches('-').to_lowercase();
            if VALUE_FLAGS.contains(&key.as_str()) {
                values.insert(key, items.next().unwrap_or_default());
            } else {
                flags.insert(key);
            }
        }
        Args { flags, values }
    }

    fn has(&self, key: &str) -> bool {
        self.flags.contains(key)
    }

    fn value(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }
}

fn main() {
    let args = Args::parse();
    if args.has("versao") || args.has("version") {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return;
    }
    out::set_gui(args.has("gui"));
    let parent = args.value("parentpid").and_then(|p| p.parse().ok());
    let mut app = app::App::new(args.value("pasta").map(PathBuf::from), parent);

    if let Some(path) = args.value("inspectpack") {
        maint::inspect_pack(path);
        return;
    }

    app.prepare();
    if args.has("status") {
        maint::status(&app);
        return;
    }
    if app.local_session_running() {
        out::fail(&t!(
            "O servidor já está aberto em outra janela neste PC. Feche por lá (stop) antes.",
            "The server is already open in another window on this PC. Close it there (stop) first."
        ));
    }
    if let Some(url) = args.value("setwebhook") {
        return maint::set_webhook(&app, url);
    }
    if args.has("synconly") {
        return maint::sync(&app);
    }
    if args.has("listversions") {
        return maint::list_versions(&app);
    }
    if let Some(value) = args.value("setserver") {
        return maint::set_server(&app, value);
    }
    if let Some(value) = args.value("importpack") {
        return maint::import_pack(&app, value);
    }
    if let Some(message) = args.value("savechanges") {
        return maint::save_changes(&app, message);
    }
    if args.has("updateprogram") {
        return maint::update_program(&app);
    }
    if let Some(value) = args.value("setdirect") {
        return maint::set_direct(&app, value);
    }
    if args.has("settunnel") {
        return maint::set_tunnel(&app);
    }
    if args.has("listsaves") {
        return maint::list_saves(&app);
    }
    if let Some(target) = args.value("restore") {
        return maint::restore(&app, target);
    }
    if let Some(keep) = args.value("prune") {
        return maint::prune(&app, keep.trim().parse().unwrap_or(0));
    }
    if args.has("saveonly") {
        return maint::save_only(&app);
    }
    session::host(&mut app, args.has("force"));
}
