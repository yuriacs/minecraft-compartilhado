//! Coisas do Windows: manter o PC acordado, saber se um processo ainda existe,
//! e descobrir os enderecos de rede deste PC.

use std::net::{Ipv4Addr, UdpSocket};

/// Enquanto o servidor esta aberto, pede ao Windows para nao suspender o PC
/// por inatividade (se o PC de quem hosteia dormir, o servidor cai para todos).
pub fn keep_awake(on: bool) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};
        let flags = if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS };
        SetThreadExecutionState(flags);
    }
    #[cfg(not(windows))]
    let _ = on;
}

/// Momento em que o processo comecou (para nao confundir com outro processo
/// que reutilize o mesmo numero), ou `None` se ele nao existe mais.
pub fn process_started(pid: u32) -> Option<u64> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, STILL_ACTIVE};
        use windows_sys::Win32::System::Threading::{GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut code = 0u32;
        let alive = GetExitCodeProcess(handle, &mut code) != 0 && code == STILL_ACTIVE as u32;
        let empty = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut created, mut exited, mut kernel, mut user) = (empty, empty, empty, empty);
        let ok = GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) != 0;
        CloseHandle(handle);
        if !alive || !ok {
            return None;
        }
        Some(((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64)
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        Some(0)
    }
}

pub fn process_alive(pid: u32) -> bool {
    process_started(pid).is_some()
}

/// IP deste PC na rede do Radmin VPN (que usa a faixa 26.x.x.x), se houver.
pub fn radmin_ip() -> Option<String> {
    let interfaces = if_addrs::get_if_addrs().ok()?;
    let mut fallback = None;
    for interface in interfaces {
        let if_addrs::IfAddr::V4(v4) = &interface.addr else { continue };
        let ip = v4.ip;
        if interface.name.to_lowercase().contains("radmin") {
            return Some(ip.to_string());
        }
        if ip.octets()[0] == 26 && fallback.is_none() {
            fallback = Some(ip.to_string());
        }
    }
    fallback
}

/// IP deste PC na rede de casa: o da placa por onde sai a internet (e nao o de
/// VPNs como o Radmin). Abrir um socket UDP "conectado" nao manda nada pela
/// rede; so faz o Windows escolher a placa da rota padrao.
pub fn lan_ip() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

/// IPv4 que funciona de fora? (descarta redes internas e a faixa de CGNAT)
pub fn is_public_ip(text: &str) -> bool {
    let Ok(ip) = text.trim().parse::<Ipv4Addr>() else { return false };
    let b = ip.octets();
    !(b[0] == 10
        || b[0] == 127
        || b[0] == 0
        || (b[0] == 192 && b[1] == 168)
        || (b[0] == 172 && (16..=31).contains(&b[1]))
        || (b[0] == 169 && b[1] == 254)
        || (b[0] == 100 && (64..=127).contains(&b[1])))
}

/// Procura um arquivo pelo nome dentro de uma pasta (e subpastas).
pub fn find_file(folder: &std::path::Path, name: &str) -> Option<std::path::PathBuf> {
    let entries = std::fs::read_dir(folder).ok()?;
    let mut folders = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            folders.push(path);
        } else if path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name)) {
            return Some(path);
        }
    }
    folders.sort();
    folders.iter().find_map(|f| find_file(f, name))
}

/// Tamanho total de uma pasta, em bytes.
pub fn folder_size(folder: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(folder) else { return 0 };
    entries
        .flatten()
        .map(|e| {
            let path = e.path();
            if path.is_dir() {
                folder_size(&path)
            } else {
                e.metadata().map(|m| m.len()).unwrap_or(0)
            }
        })
        .sum()
}
