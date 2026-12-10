//! Conexao direta: pede ao roteador deste PC, por UPnP, para encaminhar a
//! porta do servidor. Quando da certo, os amigos conectam direto no IP
//! publico de quem hosteia, sem VPN e sem passar por terceiros. Nao funciona
//! se o roteador tiver o UPnP desligado ou se a operadora compartilhar o IP
//! entre varios clientes (CGNAT).
//!
//! Falamos com o roteador direto (busca SSDP + pedidos SOAP), sem a API de
//! UPnP do Windows, que nao funciona quando a rede esta marcada como "Publica".

use crate::net;
use regex::Regex;
use std::net::{Ipv4Addr, UdpSocket};
use std::time::{Duration, Instant};

/// Onde mandar os pedidos de porta de um roteador.
#[derive(Clone, Debug)]
pub struct Router {
    pub url: String,
    pub service: String,
}

const SEARCH_TARGETS: [&str; 3] = [
    "urn:schemas-upnp-org:device:InternetGatewayDevice:1",
    "urn:schemas-upnp-org:service:WANIPConnection:1",
    "urn:schemas-upnp-org:service:WANPPPConnection:1",
];

/// Acha o roteador pela rede local. `None` se nenhum responder.
pub fn find_router(local_ip: Ipv4Addr) -> Option<Router> {
    let mut locations: Vec<String> = Vec::new();
    if let Ok(test) = std::env::var("MC_TESTE_UPNP") {
        locations.push(test); // so para os testes: endereco de um roteador simulado
    } else if let Ok(socket) = UdpSocket::bind((local_ip, 0)) {
        let _ = socket.set_read_timeout(Some(Duration::from_millis(2500)));
        for target in SEARCH_TARGETS {
            let message = format!(
                "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {target}\r\n\r\n"
            );
            let _ = socket.send_to(message.as_bytes(), "239.255.255.250:1900");
        }
        let location = Regex::new(r"(?im)^LOCATION:\s*(\S+)").unwrap();
        let deadline = Instant::now() + Duration::from_secs(4);
        let mut buffer = [0u8; 4096];
        while Instant::now() < deadline {
            match socket.recv_from(&mut buffer) {
                Ok((size, _)) => {
                    let answer = String::from_utf8_lossy(&buffer[..size]);
                    if let Some(found) = location.captures(&answer) {
                        let url = found[1].to_string();
                        if !locations.contains(&url) {
                            locations.push(url);
                        }
                    }
                }
                Err(_) => break,
            }
        }
    }

    let block = Regex::new(r"(?s)<service>.*?</service>").unwrap();
    let service_type = Regex::new(r"<serviceType>\s*(urn:schemas-upnp-org:service:WAN(?:IP|PPP)Connection:\d)\s*</serviceType>").unwrap();
    let control = Regex::new(r"<controlURL>\s*([^<\s]+)\s*</controlURL>").unwrap();
    for location in locations {
        let Ok(xml) = net::get_text(&location, 6) else { continue };
        for service in block.find_iter(&xml) {
            let text = service.as_str();
            let (Some(kind), Some(path)) = (service_type.captures(text), control.captures(text)) else { continue };
            return Some(Router { url: join_url(&location, &path[1]), service: kind[1].to_string() });
        }
    }
    None
}

/// Resolve o endereco de controle (as vezes relativo) a partir da descricao.
fn join_url(base: &str, path: &str) -> String {
    if path.starts_with("http://") || path.starts_with("https://") {
        return path.to_string();
    }
    let scheme_end = base.find("://").map(|i| i + 3).unwrap_or(0);
    let host_end = base[scheme_end..].find('/').map(|i| i + scheme_end).unwrap_or(base.len());
    if path.starts_with('/') {
        return format!("{}{}", &base[..host_end], path);
    }
    let dir_end = base.rfind('/').filter(|&i| i >= host_end).map(|i| i + 1).unwrap_or(base.len());
    let mut joined = base[..dir_end].to_string();
    if !joined.ends_with('/') {
        joined.push('/');
    }
    joined + path
}

/// Manda um pedido ao roteador e devolve a resposta.
pub fn action(router: &Router, action: &str, arguments: &str) -> Result<String, String> {
    let body = format!(
        "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u=\"{service}\">{arguments}</u:{action}></s:Body></s:Envelope>",
        service = router.service
    );
    net::soap(&router.url, &format!("\"{}#{action}\"", router.service), &body)
}

/// Abre a porta. Devolve o IP externo que o roteador informou.
pub fn add_port(router: &Router, port: u16, local_ip: Ipv4Addr) -> Result<String, String> {
    let mapping = format!(
        "<NewRemoteHost></NewRemoteHost><NewExternalPort>{port}</NewExternalPort><NewProtocol>TCP</NewProtocol><NewInternalPort>{port}</NewInternalPort><NewInternalClient>{local_ip}</NewInternalClient><NewEnabled>1</NewEnabled><NewPortMappingDescription>Minecraft Compartilhado</NewPortMappingDescription><NewLeaseDuration>0</NewLeaseDuration>"
    );
    action(router, "AddPortMapping", &mapping)?;
    let answer = action(router, "GetExternalIPAddress", "")?;
    let external = Regex::new(r"<NewExternalIPAddress>\s*([^<\s]*)\s*</NewExternalIPAddress>").unwrap();
    Ok(external.captures(&answer).map(|c| c[1].to_string()).unwrap_or_default())
}

/// Fecha a porta que esta sessao abriu.
pub fn remove_port(router: &Router, port: u16) {
    let mapping = format!("<NewRemoteHost></NewRemoteHost><NewExternalPort>{port}</NewExternalPort><NewProtocol>TCP</NewProtocol>");
    let _ = action(router, "DeletePortMapping", &mapping);
}

#[cfg(test)]
mod tests {
    use super::join_url;

    #[test]
    fn resolve_control_url() {
        assert_eq!(join_url("http://192.168.1.1:5000/rootDesc.xml", "/ctl/IPConn"), "http://192.168.1.1:5000/ctl/IPConn");
        assert_eq!(join_url("http://192.168.1.1:5000/desc/root.xml", "ctl/IPConn"), "http://192.168.1.1:5000/desc/ctl/IPConn");
        assert_eq!(join_url("http://192.168.1.1:5000", "x"), "http://192.168.1.1:5000/x");
        assert_eq!(join_url("http://a/b.xml", "http://c/d"), "http://c/d");
    }
}
