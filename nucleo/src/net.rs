//! Acesso a internet: APIs em JSON, downloads e avisos do Discord.

use serde_json::Value;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

pub const USER_AGENT: &str = "mc-compartilhado/2.0";

fn agent(timeout_secs: u64) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .user_agent(USER_AGENT)
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(timeout_secs))
        .timeout_write(Duration::from_secs(timeout_secs))
        .build()
}

fn describe(error: ureq::Error) -> String {
    match error {
        ureq::Error::Status(code, response) => format!("{code}: {}", response.status_text()),
        ureq::Error::Transport(transport) => transport.to_string(),
    }
}

pub fn get_text(url: &str, timeout_secs: u64) -> Result<String, String> {
    agent(timeout_secs)
        .get(url)
        .call()
        .map_err(describe)?
        .into_string()
        .map_err(|e| e.to_string())
}

pub fn get_json(url: &str, timeout_secs: u64) -> Result<Value, String> {
    let text = get_text(url, timeout_secs)?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

/// Baixa para um arquivo. Usa um nome temporario e so troca no fim, para um
/// download interrompido nunca deixar um arquivo pela metade com o nome certo.
pub fn download(url: &str, target: &Path) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let partial = target.with_extension(format!(
        "{}.baixando",
        target.extension().and_then(|e| e.to_str()).unwrap_or("")
    ));
    let response = agent(120).get(url).call().map_err(describe)?;
    let mut reader = response.into_reader();
    let result = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&partial)?;
        std::io::copy(&mut reader, &mut file)?;
        file.flush()?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_file(&partial);
        return Err(error.to_string());
    }
    std::fs::rename(&partial, target).map_err(|e| e.to_string())
}

pub fn post_json(url: &str, body: &Value, timeout_secs: u64) -> Result<(), String> {
    agent(timeout_secs)
        .post(url)
        .set("Content-Type", "application/json; charset=utf-8")
        .send_string(&body.to_string())
        .map_err(describe)?;
    Ok(())
}

/// Pedido SOAP (usado para falar com o roteador por UPnP).
pub fn soap(url: &str, soap_action: &str, body: &str) -> Result<String, String> {
    agent(8)
        .post(url)
        .set("Content-Type", "text/xml; charset=\"utf-8\"")
        .set("SOAPAction", soap_action)
        .send_string(body)
        .map_err(describe)?
        .into_string()
        .map_err(|e| e.to_string())
}

/// Manda um aviso para o canal do Discord do grupo. Nunca atrapalha o
/// servidor: qualquer erro aqui so faz devolver `false`.
pub fn discord(url: &str, text: &str) -> bool {
    if url.is_empty() {
        return false;
    }
    // allowed_mentions vazio: um nick como "@everyone" nao marca ninguem
    let payload = serde_json::json!({ "content": text, "allowed_mentions": { "parse": [] } });
    post_json(url, &payload, 10).is_ok()
}
