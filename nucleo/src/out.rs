//! Saida de mensagens, idioma e leitura da entrada.
//!
//! O nucleo conversa com a janela (ou com o console) so por texto:
//! - linhas comuns sao mensagens para a pessoa ler;
//! - linhas que comecam com "@@" sao avisos para a janela (estado, perguntas,
//!   respostas em JSON) e nao aparecem para a pessoa;
//! - a entrada traz as respostas das perguntas e os comandos do servidor.

use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Mutex, OnceLock};

static GUI: AtomicBool = AtomicBool::new(false);
static EN: AtomicBool = AtomicBool::new(false);
static GROUP_EN: AtomicBool = AtomicBool::new(false);

pub fn set_gui(on: bool) {
    GUI.store(on, Ordering::Relaxed)
}
pub fn gui() -> bool {
    GUI.load(Ordering::Relaxed)
}
pub fn set_en(on: bool) {
    EN.store(on, Ordering::Relaxed)
}
pub fn en() -> bool {
    EN.load(Ordering::Relaxed)
}
pub fn set_group_en(on: bool) {
    GROUP_EN.store(on, Ordering::Relaxed)
}
pub fn group_en() -> bool {
    GROUP_EN.load(Ordering::Relaxed)
}

/// Texto no idioma deste PC: `t!("portugues {x}", "english {x}")`.
#[macro_export]
macro_rules! t {
    ($pt:literal, $en:literal) => {
        if $crate::out::en() {
            format!($en)
        } else {
            format!($pt)
        }
    };
}

/// Texto no idioma do grupo (avisos do Discord), para o canal nao misturar linguas.
#[macro_export]
macro_rules! tg {
    ($pt:literal, $en:literal) => {
        if $crate::out::group_en() {
            format!($en)
        } else {
            format!($pt)
        }
    };
}

/// Escreve uma linha. Nunca derruba o programa: se a janela fechou e a saida
/// quebrou, o salvamento do mundo precisa continuar mesmo assim.
pub fn line(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{text}");
    let _ = out.flush();
}

/// Mensagem de etapa: "==> texto", com uma linha em branco antes.
pub fn say(msg: &str) {
    line("");
    line(&format!("==> {msg}"));
}

/// Aviso para a janela ("@@..."). No console nao aparece.
pub fn emit(text: &str) {
    if gui() {
        line(&format!("@@{text}"));
    }
}

/// Mostra o erro e encerra com codigo 1.
pub fn fail(msg: &str) -> ! {
    line("");
    line(&format!("{}: {msg}", if en() { "ERROR" } else { "ERRO" }));
    std::process::exit(1);
}

// ---------------------------------------------------------------- entrada
//
// A entrada e lida por uma thread propria: a sessao do servidor precisa
// repassar comandos sem ficar parada esperando, e as perguntas precisam
// esperar a resposta. As duas coisas usam a mesma fila.

static INPUT: OnceLock<Mutex<Receiver<Option<String>>>> = OnceLock::new();

fn input() -> &'static Mutex<Receiver<Option<String>>> {
    INPUT.get_or_init(|| {
        let (sender, receiver) = channel();
        std::thread::spawn(move || {
            let stdin = std::io::stdin();
            let mut reader = stdin.lock();
            let mut buffer = Vec::new();
            loop {
                buffer.clear();
                match reader.read_until(b'\n', &mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let text = String::from_utf8_lossy(&buffer);
                        let text = text.trim_end_matches(['\r', '\n']).to_string();
                        if sender.send(Some(text)).is_err() {
                            return;
                        }
                    }
                }
            }
            let _ = sender.send(None);
        });
        Mutex::new(receiver)
    })
}

/// Le a proxima linha da entrada, esperando. `None` quando a entrada acabou.
pub fn read_line() -> Option<String> {
    input().lock().ok()?.recv().ok().flatten()
}

/// O que ja chegou na entrada, sem esperar.
pub enum Pending {
    Line(String),
    Nothing,
    Closed,
}

pub fn try_line() -> Pending {
    let Ok(receiver) = input().lock() else { return Pending::Closed };
    match receiver.try_recv() {
        Ok(Some(text)) => Pending::Line(text),
        Ok(None) => Pending::Closed,
        Err(TryRecvError::Empty) => Pending::Nothing,
        Err(TryRecvError::Disconnected) => Pending::Closed,
    }
}

/// Pergunta sim/nao. Na janela manda o codigo da pergunta ("@@ASK@@codigo")
/// e le a resposta (s/n); no console pergunta direto.
pub fn confirm(question: &str, code: &str) -> bool {
    let answer = if gui() {
        emit(&format!("ASK@@{code}"));
        read_line()
    } else {
        let mut out = std::io::stdout().lock();
        let _ = write!(out, "{question} {}: ", if en() { "(y/n)" } else { "(s/n)" });
        let _ = out.flush();
        drop(out);
        read_line()
    };
    matches!(answer.as_deref().and_then(|a| a.trim().chars().next()), Some('s' | 'S' | 'y' | 'Y'))
}

/// Pergunta um texto no console (so usado fora da janela).
pub fn ask_text(question: &str) -> String {
    let mut out = std::io::stdout().lock();
    let _ = write!(out, "{question}: ");
    let _ = out.flush();
    drop(out);
    read_line().unwrap_or_default().trim().to_string()
}
