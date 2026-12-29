//! La computadora, compartida por las conversaciones: una por vez, con permiso por programa y un freno.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};

use crate::rules::{self, Place};
use crate::system::{App, Kind, Node, System};

const STOPPED: &str = "El usuario frenó el uso de la computadora. No sigas con esto: contale qué quedó hecho y qué no, y esperá.";
const REFUSED: &str = "El usuario no lo permitió. No lo intentes por otro camino: preguntale cómo seguir.";
/// Lo que dura el turno de una conversación después de su última acción.
const TURN: Duration = Duration::from_secs(60);
/// Lo que el aviso sigue en pantalla después de una acción.
const SHOWN: Duration = Duration::from_secs(6);
const SHORT: Duration = Duration::from_secs(600);
const LINES: usize = 250;
const PAGE: usize = 16_000;
const VALUE: usize = 1_500;

/// Le pregunta al usuario en su conversación. `None`: no se pudo o no contestó.
pub trait Ask: Send {
    fn ask(&self, method: &str, params: Value) -> Option<Value>;
}

struct Turn {
    session: u64,
    at: Instant,
    doing: String,
}

pub struct Desk<S: System> {
    system: Mutex<S>,
    turn: Mutex<Option<Turn>>,
    stops: AtomicU64,
    sessions: AtomicU64,
    /// Traduce lo que ve el usuario.
    say: fn(&str) -> String,
}

impl<S: System> Desk<S> {
    pub fn new(system: S, say: fn(&str) -> String) -> Arc<Self> {
        Arc::new(Desk { system: Mutex::new(system), turn: Mutex::new(None), stops: AtomicU64::new(0), sessions: AtomicU64::new(0), say })
    }

    /// Qué se está usando ahora, para el aviso en pantalla.
    pub fn status(&self) -> Option<String> {
        self.turn.lock().unwrap().as_ref().filter(|t| t.at.elapsed() < SHOWN).map(|t| t.doing.clone())
    }

    /// Lo aprieta el usuario: corta lo que se esté haciendo y olvida los permisos.
    pub fn stop(&self) {
        self.stops.fetch_add(1, SeqCst);
    }

    pub fn session(self: &Arc<Self>, ask: Box<dyn Ask>) -> Session<S> {
        Session {
            n: self.sessions.fetch_add(1, SeqCst), stops: self.stops.load(SeqCst), desk: self.clone(), ask,
            granted: HashMap::new(), refs: HashMap::new(), next: 0, acted: false, terminals: HashSet::new(),
        }
    }

    fn take_turn(&self, session: u64, doing: Option<String>) -> Result<()> {
        let mut turn = self.turn.lock().unwrap();
        if turn.as_ref().is_some_and(|t| t.session != session && t.at.elapsed() < TURN) {
            bail!("Otra conversación está usando la computadora. Esperá a que termine y probá de nuevo.");
        }
        let doing = doing.or_else(|| turn.take().filter(|t| t.session == session).map(|t| t.doing)).unwrap_or_default();
        *turn = Some(Turn { session, at: Instant::now(), doing });
        Ok(())
    }
}

/// Lo que puede hacer una conversación.
pub struct Session<S: System> {
    n: u64,
    stops: u64,
    desk: Arc<Desk<S>>,
    ask: Box<dyn Ask>,
    /// Programa → hasta cuándo. `None`: toda la conversación.
    granted: HashMap<String, Option<Instant>>,
    refs: HashMap<String, (i32, Node<S::Handle>)>,
    next: usize,
    /// Se hizo algo desde la última lectura: con la próxima, las referencias viejas dejan de valer.
    acted: bool,
    /// Terminales donde ya abrió su propia ventana.
    terminals: HashSet<String>,
}

impl<S: System> Drop for Session<S> {
    fn drop(&mut self) {
        let mut turn = self.desk.turn.lock().unwrap();
        if turn.as_ref().is_some_and(|t| t.session == self.n) {
            *turn = None;
        }
    }
}

impl<S: System> Session<S> {
    pub fn call(&mut self, tool: &str, args: &Value) -> Result<String> {
        self.check()?;
        self.desk.take_turn(self.n, None)?;
        self.desk.system.lock().unwrap().ready()?;
        let result = self.run(tool, args);
        self.check()?;
        self.desk.take_turn(self.n, None)?;
        result
    }

    /// Falla una vez por cada freno. Después hay que volver a pedir permiso.
    fn check(&mut self) -> Result<()> {
        let now = self.desk.stops.load(SeqCst);
        if now != self.stops {
            self.stops = now;
            self.granted.clear();
            self.refs.clear();
            bail!(STOPPED);
        }
        Ok(())
    }

    fn run(&mut self, tool: &str, args: &Value) -> Result<String> {
        let text = |k: &str| args[k].as_str().map(str::trim).filter(|t| !t.is_empty());
        let last = args["final"] == true;
        if tool == "computer_apps" {
            return Ok(self.apps());
        }
        if tool == "computer_command" {
            return self.command(text("app").unwrap_or("Terminal"), args["command"].as_str().unwrap_or_default(), args["seconds"].as_f64());
        }
        let name = text("app").context("Falta el nombre del programa")?;
        if tool == "computer_open" {
            return self.open(name, text("file"));
        }
        let app = self.enter(name)?;
        self.acted |= !matches!(tool, "computer_read" | "computer_wait");
        let desk = self.desk.clone();
        let system = || desk.system.lock().unwrap();
        match tool {
            "computer_read" => self.read(&app, text("search"), args["offset"].as_u64().unwrap_or(0) as usize),
            "computer_press" => {
                let node = self.find(&app, text("ref").context("Falta la referencia")?)?;
                touchable(node.kind)?;
                let label = if node.name.is_empty() { &node.value } else { &node.name };
                let now = system().name(&node.handle);
                if now != node.name {
                    bail!("Ese elemento cambió: ahora dice «{now}». Leé la ventana de nuevo.");
                }
                self.confirm(&app, label, last)?;
                system().press(&node.handle)?;
                Ok("Listo. Leé la ventana para ver qué cambió.".into())
            }
            "computer_write" => {
                let content = args["text"].as_str().context("Falta el texto")?;
                let node = text("ref").map(|r| self.find(&app, r)).transpose()?;
                let kind = node.as_ref().map_or_else(|| system().focused(&app), |n| n.kind);
                if rules::place(&app.id) == Place::Terminal || kind == Kind::Terminal {
                    bail!("En una terminal se escribe con computer_command, que pasa por los permisos.");
                }
                touchable(kind)?;
                system().write(&app, node.as_ref().map(|n| &n.handle), content, args["replace"] == true)?;
                Ok("Escrito. Leé la ventana si necesitás comprobar cómo quedó.".into())
            }
            "computer_menu" => {
                let path: Vec<String> = args["path"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(Into::into)).collect();
                let found = system().menu(&app, &path)?;
                if let [one] = &found[..] {
                    if one.active && path.last().is_some_and(|p| plain(p) == plain(&one.name)) {
                        self.confirm(&app, &path.join(" > "), last)?;
                        system().press(&one.handle)?;
                        return Ok("Elegido. Leé la ventana para ver qué cambió.".into());
                    }
                }
                let list: Vec<String> = found.iter().map(|n| format!("{}{}", n.name, if n.state.is_empty() { String::new() } else { format!(" ({})", n.state.join(", ")) })).collect();
                Ok(if list.is_empty() { "Ese menú está vacío".into() } else { list.join("\n") })
            }
            "computer_key" => {
                let key = text("key").context("Falta la tecla")?;
                let with: Vec<String> = args["with"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(Into::into)).collect();
                let kind = system().focused(&app);
                if rules::place(&app.id) == Place::Terminal || kind == Kind::Terminal {
                    if !rules::key_in_terminal(key, &with) {
                        bail!("En una terminal solo se puede frenar o salir: control+c, Escape, q. Los comandos van con computer_command.");
                    }
                } else if !(kind == Kind::Password && with.is_empty() && matches!(key.to_lowercase().as_str(), "tab" | "escape")) {
                    touchable(kind)?;
                }
                let button = if matches!(key.to_lowercase().as_str(), "enter" | "return") { system().default_button(&app) } else { String::new() };
                let shown = with.iter().map(String::as_str).chain([key]).collect::<Vec<_>>().join("+");
                let label = if button.is_empty() { shown } else { button };
                self.confirm(&app, &label, last || rules::risky_key(key, &with))?;
                system().key(&app, key, &with)?;
                Ok("Listo. Leé la ventana para ver qué cambió.".into())
            }
            "computer_wait" => self.wait(&app, text("text"), args["seconds"].as_f64().unwrap_or(5.0).clamp(0.0, 20.0)),
            _ => bail!("No existe la herramienta {tool}"),
        }
    }

    fn apps(&self) -> String {
        let all = self.desk.system.lock().unwrap().apps();
        all.iter().map(|a| format!("{}{}", a.name, if a.front { " (adelante)" } else { "" })).collect::<Vec<_>>().join("\n")
    }

    fn running(&self, name: &str) -> Option<App> {
        let all = self.desk.system.lock().unwrap().apps();
        let wanted = plain(name);
        let by = |f: &dyn Fn(&App) -> bool| all.iter().find(|a| f(a)).cloned();
        by(&|a| plain(&a.name) == wanted || a.id.eq_ignore_ascii_case(name)).or_else(|| by(&|a| plain(&a.name).split(' ').any(|w| w == wanted)))
    }

    /// Un programa abierto que ya se puede usar, o el motivo por el que no.
    fn enter(&mut self, name: &str) -> Result<App> {
        let app = self.running(name).with_context(|| format!("{name} no está abierto. Abrilo con computer_open."))?;
        if rules::place(&app.id) == Place::Editor {
            bail!("Kravn no maneja editores de código por la pantalla: usá tus herramientas para archivos y comandos.");
        }
        self.permit(&app.id, &app.name)?;
        let title = self.desk.system.lock().unwrap().title(&app);
        if rules::secure_window(&app.id, &title) {
            bail!("Kravn no puede usar los ajustes de seguridad de la computadora. Los cambia el usuario.");
        }
        Ok(app)
    }

    /// Lo prohibido no se pregunta: ni el usuario apurado ni «Sin permisos» lo habilitan.
    fn permit(&mut self, id: &str, name: &str) -> Result<()> {
        match rules::place(id) {
            Place::Forbidden => bail!("Kravn no puede usar {name}: guarda claves, pide contraseñas o es el propio Kravn. Eso lo hace el usuario."),
            Place::Runner => bail!("{name} ejecuta lo que se escribe adentro. Usá computer_command, que pasa por los permisos."),
            _ => {}
        }
        let say = self.desk.say;
        if !self.granted.get(id).is_some_and(|until| until.is_none_or(|t| t > Instant::now())) {
            let (all, short, no) = (say("En esta conversación"), say("Por 10 minutos"), say("No"));
            let question = json!({"question": say(&format!("¿Kravn puede usar {name}?")), "header": say("Computadora"), "multiSelect": false, "options": [
                {"label": all, "description": say("Lee sus ventanas, aprieta botones y escribe")}, {"label": short, "description": ""}, {"label": no, "description": ""},
            ]});
            let picked = self.ask.ask("kravn/question", json!({"questions": [question]})).unwrap_or_default();
            // «Sin permisos»: pasa esta vez, sin quedar autorizado.
            if picked != "once" {
                let picked = picked[0][0].as_str().unwrap_or_default().to_string();
                if picked == all {
                    self.granted.insert(id.into(), None);
                } else if picked == short {
                    self.granted.insert(id.into(), Some(Instant::now() + SHORT));
                } else {
                    bail!(REFUSED);
                }
            }
            self.check()?;
        }
        self.desk.take_turn(self.n, Some(say(&format!("Kravn está usando {name}"))))
    }

    /// `own`: lo pregunta Kravn, así que «Sin permisos» lo contesta solo. Una regla del usuario, no.
    fn confirm(&mut self, app: &App, label: &str, last: bool) -> Result<()> {
        if last || rules::risky(label) {
            let say = self.desk.say;
            let title = say(&format!("Confirmar en {}", app.name));
            if self.ask.ask("kravn/confirm", json!({"title": title, "detail": label, "own": true})) != Some(json!(true)) {
                bail!(REFUSED);
            }
        }
        self.check()
    }

    fn open(&mut self, name: &str, file: Option<&str>) -> Result<String> {
        let running = self.running(name).map(|a| (a.name, a.id));
        let (name, id) = match running {
            Some(found) => found,
            None => self.desk.system.lock().unwrap().installed(name).with_context(|| format!("No encontré un programa llamado {name}"))?,
        };
        let file = file.map(Path::new);
        if let Some(f) = file {
            if !f.is_absolute() || !f.exists() {
                bail!("No existe el archivo {}. Tiene que ser la ruta completa.", f.display());
            }
            if rules::runs(f) || matches!(rules::place(&id), Place::Terminal) {
                bail!("Abrir ese archivo sería ejecutarlo. Usá computer_command, que pasa por los permisos.");
            }
        }
        self.permit(&id, &name)?;
        let app = self.desk.system.lock().unwrap().open(&id, file)?;
        Ok(format!("{} está abierto y adelante. Leelo con computer_read.", app.name))
    }

    fn find(&self, app: &App, at: &str) -> Result<Node<S::Handle>> {
        let (_, node) = self.refs.get(at).filter(|(pid, _)| *pid == app.pid).with_context(|| format!("La referencia {at} no es de la última lectura de {}. Leela de nuevo.", app.name))?;
        Ok(node.clone())
    }

    fn read(&mut self, app: &App, search: Option<&str>, offset: usize) -> Result<String> {
        let window = self.desk.system.lock().unwrap().read(app)?;
        // Leer de a partes, sin tocar nada en el medio, no invalida lo anterior.
        if std::mem::take(&mut self.acted) {
            self.refs.clear();
        }
        let mut lines = vec![];
        for node in window.nodes {
            let at = (node.active && node.kind != Kind::Kravn).then(|| {
                self.next += 1;
                format!("e{}", self.next)
            });
            lines.push(line(&node, at.as_deref()));
            if let Some(at) = at {
                self.refs.insert(at, (app.pid, node));
            }
        }
        if let Some(s) = search.map(plain) {
            lines.retain(|l| plain(l).contains(&s));
        }
        let total = lines.len();
        let mut out = format!("Ventana de {}: «{}»\n", app.name, window.title);
        let mut shown = 0;
        for l in lines.iter().skip(offset).take(LINES) {
            if out.len() + l.len() > PAGE && shown > 0 {
                break;
            }
            out.push_str(l);
            out.push('\n');
            shown += 1;
        }
        if total == 0 {
            out.push_str(if search.is_some() { "Nada con ese texto.\n" } else { "No informa qué tiene adentro. Probá con computer_menu y computer_key.\n" });
        }
        if offset + shown < total {
            out.push_str(&format!("Faltan {} renglones: seguí con offset {}.\n", total - offset - shown, offset + shown));
        }
        if window.cut {
            out.push_str("La ventana tiene más cosas de las que se pueden leer: usá search o desplazala.\n");
        }
        if !window.others.is_empty() {
            out.push_str(&format!("Otras ventanas: {}\n", window.others.join(" · ")));
        }
        Ok(out)
    }

    fn wait(&mut self, app: &App, text: Option<&str>, seconds: f64) -> Result<String> {
        let end = Instant::now() + Duration::from_secs_f64(seconds);
        let wanted = text.map(plain);
        loop {
            self.check()?;
            if let Some(w) = &wanted {
                let window = self.desk.system.lock().unwrap().read(app)?;
                if plain(&window.title).contains(w) || window.nodes.iter().any(|n| plain(&n.name).contains(w) || plain(&n.value).contains(w)) {
                    return Ok("Apareció.".into());
                }
            }
            if Instant::now() >= end {
                return if wanted.is_some() { bail!("No apareció en {seconds} segundos.") } else { Ok("Listo.".into()) };
            }
            std::thread::sleep(Duration::from_millis(250).min(end.saturating_duration_since(Instant::now())));
        }
    }

    fn command(&mut self, name: &str, text: &str, seconds: Option<f64>) -> Result<String> {
        let text = rules::command(text).map_err(anyhow::Error::msg)?;
        let (name, id) = match self.running(name).map(|a| (a.name, a.id)) {
            Some(found) => found,
            None => self.desk.system.lock().unwrap().installed(name).with_context(|| format!("No encontré la terminal {name}"))?,
        };
        if rules::place(&id) != Place::Terminal {
            bail!("{name} no es una terminal que Kravn conozca.");
        }
        self.permit(&id, &name)?;
        let answer = self.ask.ask("kravn/command", json!({"command": text})).unwrap_or_default();
        if answer != true {
            bail!("{}", answer["denied"].as_str().unwrap_or(REFUSED));
        }
        self.check()?;
        let mut system = self.desk.system.lock().unwrap();
        let app = system.open(&id, None)?;
        // En una ventana propia: la del usuario puede tener algo corriendo.
        if self.terminals.insert(id) {
            system.key(&app, "n", &["command".into()])?;
            std::thread::sleep(Duration::from_millis(900));
        }
        // Lo que hubiera quedado escrito se sumaría al comando que aprobó el usuario.
        for key in ["e", "u"] {
            system.key(&app, key, &["control".into()])?;
        }
        system.write(&app, None, text, false)?;
        let before = content(&mut *system, &app)?;
        system.key(&app, "Enter", &[])?;
        drop(system);
        let end = Instant::now() + Duration::from_secs_f64(seconds.unwrap_or(20.0).clamp(1.0, 120.0));
        let (mut last, mut since) = (before.clone(), Instant::now());
        let quiet = loop {
            std::thread::sleep(Duration::from_millis(300));
            self.check()?;
            self.desk.take_turn(self.n, None)?;
            let now = content(&mut *self.desk.system.lock().unwrap(), &app)?;
            if now != last {
                (last, since) = (now, Instant::now());
            } else if last != before && since.elapsed() > Duration::from_millis(1500) {
                break true;
            }
            if Instant::now() >= end {
                break false;
            }
        };
        let tail: Vec<&str> = last.trim_end().lines().rev().take(80).collect();
        let tail = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
        Ok(format!("{}\n\n{tail}", if quiet { "La terminal muestra:" } else { "Puede seguir corriendo. Hasta ahora la terminal muestra:" }))
    }
}

fn content<S: System>(system: &mut S, app: &App) -> Result<String> {
    Ok(system.read(app)?.nodes.into_iter().map(|n| n.value).filter(|v| !v.is_empty()).collect::<Vec<_>>().join("\n"))
}

fn touchable(kind: Kind) -> Result<()> {
    match kind {
        Kind::Plain => Ok(()),
        Kind::Password => bail!("Las contraseñas las escribe el usuario: pedíselo y esperá."),
        Kind::Terminal => bail!("Es una terminal: usá computer_command, que pasa por los permisos."),
        Kind::Kravn => bail!("Ese es el chat de Kravn: solo lo usa el usuario."),
    }
}

fn line<H>(n: &Node<H>, at: Option<&str>) -> String {
    let mut out = "  ".repeat(n.depth.min(8));
    if let Some(at) = at {
        out.push_str(&format!("[{at}] "));
    }
    out.push_str(n.role);
    if !n.name.is_empty() {
        out.push_str(&format!(" «{}»", clip(&n.name, 200)));
    }
    if n.kind != Kind::Password && !n.value.is_empty() && n.value != n.name {
        out.push_str(&format!(": {}", clip(&n.value, VALUE)));
    }
    if !n.state.is_empty() {
        out.push_str(&format!(" ({})", n.state.join(", ")));
    }
    out
}

fn clip(text: &str, max: usize) -> String {
    let all = text.chars().count();
    if all <= max { text.into() } else { format!("{}… (tiene {all} letras)", text.chars().take(max).collect::<String>()) }
}

/// Para comparar nombres: sin mayúsculas, acentos, puntos suspensivos ni marcas invisibles.
pub fn plain(text: &str) -> String {
    let one = |c: char| match c {
        'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        c if c.is_whitespace() => ' ',
        c => c,
    };
    let text: String = text.to_lowercase().chars().filter(|c| !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2068}' | '\u{2069}')).map(one).collect();
    text.trim().trim_end_matches(['…', '.']).trim_end().into()
}

#[cfg(test)]
mod tests;
