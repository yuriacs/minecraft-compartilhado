//! Abre o Minecraft Compartilhado sem janela de console.
//!
//! O atalho antigo abria o powershell.exe direto. Ele e um programa de console,
//! entao o Windows criava a janela preta antes de o PowerShell conseguir
//! esconde-la, e ela piscava na tela. Este programa e de janela (nao de
//! console) e abre o PowerShell com CREATE_NO_WINDOW: nenhum console aparece.

#![windows_subsystem = "windows"]

use std::path::PathBuf;
use std::process::Command;

fn main() {
    let folder = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(PathBuf::from))
        .unwrap_or_default();
    let launcher = folder.join("launcher.ps1");
    if !launcher.is_file() {
        show_error(&format!("Não achei o arquivo {}.\nReinstale o Minecraft Compartilhado.", launcher.display()));
        return;
    }
    let system = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let powershell = system.join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut command = Command::new(powershell);
    command
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File"])
        .arg(&launcher)
        .args(std::env::args_os().skip(1))
        .current_dir(&folder);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    if let Err(error) = command.spawn() {
        show_error(&format!("Não consegui abrir o Minecraft Compartilhado.\n{error}"));
    }
}

fn show_error(text: &str) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        MessageBoxW(std::ptr::null_mut(), wide(text).as_ptr(), wide("Minecraft Compartilhado").as_ptr(), MB_OK | MB_ICONERROR);
    }
    #[cfg(not(windows))]
    eprintln!("{text}");
}
