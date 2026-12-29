//! El lado de la app: atiende a cada conversación que llega por el socket. Un JSON por línea.
//!
//! La primera línea dice en qué conversación preguntar: `{"host": "/ruta/del/socket"}`. La app le pregunta a Kravn
//! directamente, y antes comprueba quién atiende ahí: si no, cualquier programa podría contestarse solo que sí.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::{json, Value};

use crate::desk::{Ask, Desk};
use crate::socket;
use crate::system::System;

/// `true` si del otro lado está Kravn.
pub type Trust = fn(&UnixStream) -> bool;

/// Atiende hasta que se cierre la app.
pub fn run<S: System>(desk: Arc<Desk<S>>, data: &Path, trust: Trust) -> Result<()> {
    let path = socket(data);
    let dir = path.parent().context("sin carpeta")?;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).with_context(|| format!("No se pudo abrir {}", path.display()))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    for stream in listener.incoming().map_while(Result::ok) {
        let desk = desk.clone();
        std::thread::spawn(move || client(&desk, stream, trust));
    }
    Ok(())
}

fn client<S: System>(desk: &Arc<Desk<S>>, stream: UnixStream, trust: Trust) -> Option<()> {
    let mut out = stream.try_clone().ok()?;
    let mut lines = BufReader::new(stream).lines().map_while(Result::ok).filter_map(|l| serde_json::from_str::<Value>(&l).ok());
    let host = lines.next()?["host"].as_str()?.to_string();
    let gone = Arc::new(AtomicBool::new(false));
    let mut session = desk.session(Box::new(Kravn { host: host.into(), trust, gone: gone.clone() }));
    let (tx, rx) = std::sync::mpsc::channel::<Value>();
    std::thread::spawn(move || {
        for v in lines {
            if v["cancel"] == true {
                gone.store(true, SeqCst);
            } else if tx.send(v).is_err() {
                return;
            }
        }
        // Se cerró la conversación: lo que esperaba respuesta ya no la va a tener.
        gone.store(true, SeqCst);
    });
    for v in rx {
        let answer = match session.call(v["tool"].as_str().unwrap_or_default(), &v["args"]) {
            Ok(text) => json!({"text": text}),
            Err(e) => json!({"error": format!("{e:#}")}),
        };
        out.write_all(format!("{answer}\n").as_bytes()).ok()?;
    }
    Some(())
}

/// Pregunta en la conversación.
struct Kravn {
    host: PathBuf,
    trust: Trust,
    gone: Arc<AtomicBool>,
}

impl Ask for Kravn {
    fn ask(&self, method: &str, params: Value) -> Option<Value> {
        self.gone.store(false, SeqCst);
        let mut stream = UnixStream::connect(&self.host).ok()?;
        if !(self.trust)(&stream) {
            return None;
        }
        stream.write_all(format!("{}\n", json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})).as_bytes()).ok()?;
        stream.set_read_timeout(Some(Duration::from_millis(400))).ok()?;
        let (mut all, mut part) = (vec![], [0; 4096]);
        while !all.ends_with(b"\n") {
            match stream.read(&mut part) {
                Ok(0) => return None,
                Ok(n) => all.extend_from_slice(&part[..n]),
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {
                    if self.gone.load(SeqCst) {
                        return None;
                    }
                }
                Err(_) => return None,
            }
        }
        serde_json::from_slice::<Value>(&all).ok()?.get("result").cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{App, Kind, Node, Window};

    struct Pad;

    impl System for Pad {
        type Handle = ();
        fn ready(&mut self) -> Result<()> { Ok(()) }
        fn apps(&mut self) -> Vec<App> { vec![App { name: "Notas".into(), id: "com.apple.Notes".into(), pid: 7, front: true }] }
        fn installed(&mut self, _: &str) -> Option<(String, String)> { None }
        fn open(&mut self, _: &str, _: Option<&Path>) -> Result<App> { Ok(self.apps().remove(0)) }
        fn read(&mut self, _: &App) -> Result<Window<()>> {
            Ok(Window { title: "Lista".into(), others: vec![], cut: false, nodes: vec![Node { depth: 0, role: "texto", name: "Pan".into(), value: String::new(), state: vec![], active: false, kind: Kind::Plain, handle: () }] })
        }
        fn menu(&mut self, _: &App, _: &[String]) -> Result<Vec<Node<()>>> { Ok(vec![]) }
        fn name(&mut self, _: &()) -> String { String::new() }
        fn press(&mut self, _: &()) -> Result<()> { Ok(()) }
        fn write(&mut self, _: &App, _: Option<&()>, _: &str, _: bool) -> Result<()> { Ok(()) }
        fn key(&mut self, _: &App, _: &str, _: &[String]) -> Result<()> { Ok(()) }
        fn focused(&mut self, _: &App) -> Kind { Kind::Plain }
        fn title(&mut self, _: &App) -> String { String::new() }
        fn default_button(&mut self, _: &App) -> String { String::new() }
    }

    /// Una conversación que contesta `answer`, o que no contesta nunca.
    fn host(path: &Path, answer: Option<Value>) {
        let host = UnixListener::bind(path).unwrap();
        std::thread::spawn(move || {
            let mut open = vec![];
            for mut s in host.incoming().map_while(Result::ok) {
                let mut line = String::new();
                let _ = BufReader::new(s.try_clone().unwrap()).read_line(&mut line);
                if let Some(a) = &answer {
                    let _ = s.write_all(format!("{}\n", json!({"id": 1, "result": a})).as_bytes());
                }
                open.push(s);
            }
        });
    }

    fn talk(trust: Trust, answer: Option<Value>, cancel: bool) -> Value {
        let dir = tempfile::tempdir().unwrap();
        host(&dir.path().join("host"), answer);
        let (desk, at) = (Desk::new(Pad, str::to_string), dir.path().join("app"));
        let to = at.clone();
        std::thread::spawn(move || run(desk, &to, trust));
        let mut s = (0..100).find_map(|_| {
            std::thread::sleep(Duration::from_millis(10));
            UnixStream::connect(socket(&at)).ok()
        }).unwrap();
        assert_eq!(std::fs::metadata(at.join("computer")).unwrap().permissions().mode() & 0o777, 0o700);
        s.write_all(format!("{}\n{}\n", json!({"host": dir.path().join("host")}), json!({"tool": "computer_read", "args": {"app": "Notas"}})).as_bytes()).unwrap();
        if cancel {
            std::thread::sleep(Duration::from_millis(200));
            s.write_all(b"{\"cancel\":true}\n").unwrap();
        }
        let mut line = String::new();
        BufReader::new(s).read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    #[test]
    fn the_app_asks_in_the_conversation() {
        let yes = Some(json!([["En esta conversación"]]));
        assert!(talk(|_| true, yes.clone(), false)["text"].as_str().unwrap().contains("Pan"));
        // Uno que no es Kravn contesta que sí: no sirve.
        assert!(talk(|_| false, yes, false)["error"].is_string());
        // Se detuvo mientras preguntaba.
        assert!(talk(|_| true, None, true)["error"].is_string());
    }
}
