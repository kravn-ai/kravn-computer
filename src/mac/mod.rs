//! La Mac: qué programas hay, qué tiene cada ventana y cómo usarla.

mod ax;
mod input;
pub mod trust;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace};
use objc2_foundation::{NSBundle, NSFileManager, NSString};

use crate::desk::plain;
use crate::system::{App, Kind, Node, System, Window};
use ax::Element;

const MISSING: &str = "Falta el permiso de Accesibilidad para Kravn. Pedile al usuario que lo active en Ajustes del Sistema > Privacidad y seguridad > Accesibilidad, y esperá a que te avise.";
/// Una ventana puede tener decenas de miles de elementos.
const MAX_NODES: usize = 4_000;
const MAX_TIME: Duration = Duration::from_secs(6);
const MAX_DEPTH: usize = 60;
const ATTRS: &[&str] = &["AXRole", "AXSubrole", "AXTitle", "AXDescription", "AXValue", "AXEnabled", "AXFocused", "AXSelected", "AXPlaceholderValue", "AXChildren", "AXExpanded", "AXDOMClassList", "AXHelp"];

#[derive(Default)]
pub struct Mac {
    asked: bool,
}

impl System for Mac {
    type Handle = Element;

    fn ready(&mut self) -> Result<()> {
        if ax::trusted(false) {
            return Ok(());
        }
        // El aviso de macOS, una sola vez.
        ax::trusted(!std::mem::replace(&mut self.asked, true));
        bail!(MISSING)
    }

    fn apps(&mut self) -> Vec<App> {
        let all = NSWorkspace::sharedWorkspace().runningApplications();
        all.iter().filter(|a| a.activationPolicy() == NSApplicationActivationPolicy::Regular && !a.isTerminated()).filter_map(|a| app(&a)).collect()
    }

    fn installed(&mut self, name: &str) -> Option<(String, String)> {
        let wanted = plain(name);
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Applications");
        let mut near = None;
        for dir in ["/Applications", "/System/Applications", "/System/Applications/Utilities", "/Applications/Utilities", "/System/Library/CoreServices/Applications"].map(PathBuf::from).iter().chain([&home]) {
            for path in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "app")) {
                let file = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let shown = NSFileManager::defaultManager().displayNameAtPath(&NSString::from_str(&path.to_string_lossy())).to_string();
                let shown = shown.trim_end_matches(".app").to_string();
                let names = [plain(&file), plain(&shown)];
                let exact = names.contains(&wanted);
                if exact || (near.is_none() && names.iter().any(|n| n.split(' ').any(|w| w == wanted))) {
                    let id = NSBundle::bundleWithPath(&NSString::from_str(&path.to_string_lossy())).and_then(|b| b.bundleIdentifier()).map(|s| s.to_string());
                    let Some(id) = id else { continue };
                    if exact {
                        return Some((shown, id));
                    }
                    near = Some((shown, id));
                }
            }
        }
        near
    }

    fn open(&mut self, id: &str, file: Option<&Path>) -> Result<App> {
        let mut cmd = std::process::Command::new("/usr/bin/open");
        cmd.args(["-b", id]);
        if let Some(f) = file {
            cmd.arg(f);
        }
        let out = cmd.output()?;
        if !out.status.success() {
            bail!("No se pudo abrir: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end {
            let found = NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(id)).iter().find(|a| a.isFinishedLaunching()).and_then(|a| app(&a));
            if let Some(app) = found {
                let ax = Element::app(app.pid);
                ax.set_on("AXFrontmost");
                if window(&ax).is_some() || ax.element("AXMenuBar").is_some() {
                    // Las ventanas terminan de armarse un poco después.
                    std::thread::sleep(Duration::from_millis(500));
                    return Ok(app);
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        bail!("Tarda demasiado en abrirse. Fijate si está esperando algo del usuario.")
    }

    fn read(&mut self, app: &App) -> Result<Window<Element>> {
        let root = Element::app(app.pid);
        let mut window = walk(&root)?;
        if window.nodes.len() < 12 && root.set_on("AXManualAccessibility") {
            // Los programas hechos con Electron arman la lista recién cuando alguien la pide.
            std::thread::sleep(Duration::from_millis(700));
            window = walk(&root)?;
        }
        Ok(window)
    }

    fn menu(&mut self, app: &App, path: &[String]) -> Result<Vec<Node<Element>>> {
        let root = Element::app(app.pid);
        if !path.is_empty() && !app.front {
            // Con otro programa adelante, muchas opciones figuran desactivadas.
            root.set_on("AXFrontmost");
            std::thread::sleep(Duration::from_millis(300));
        }
        let bar = root.element("AXMenuBar").context("Ese programa no informa sus menús")?;
        let mut list = bar.elements("AXChildren");
        // El primero es el de la manzana: apaga la Mac y cierra la sesión.
        if !list.is_empty() {
            list.remove(0);
        }
        for (i, name) in path.iter().enumerate() {
            let at = list.iter().find(|e| plain(&e.text("AXTitle")) == plain(name)).cloned();
            let Some(at) = at else {
                let there: Vec<String> = list.iter().map(|e| e.text("AXTitle")).filter(|t| !t.is_empty()).collect();
                bail!("No hay «{name}». Hay: {}", there.join(", "));
            };
            let inside: Vec<Element> = at.elements("AXChildren").iter().flat_map(|m| m.elements("AXChildren")).collect();
            if inside.is_empty() {
                if i + 1 < path.len() {
                    bail!("«{name}» no tiene opciones adentro");
                }
                let node = item(&at);
                if !node.active {
                    bail!("«{name}» está desactivado ahora");
                }
                return Ok(vec![node]);
            }
            list = inside;
        }
        // Se muestran las opciones de adentro: ninguna se elige sola.
        Ok(list.iter().map(item).filter(|n| !n.name.is_empty()).map(|n| Node { active: false, ..n }).collect())
    }

    fn name(&mut self, at: &Element) -> String {
        called(at, &Raw::of(&at.many(ATTRS)), true)
    }

    fn press(&mut self, at: &Element) -> Result<()> {
        let role = at.text("AXRole");
        if role.is_empty() {
            bail!("Ese elemento ya no está. Leé la ventana de nuevo.");
        }
        if matches!(role.as_str(), "AXRow" | "AXCell") && at.can_set("AXSelected") && at.set_on("AXSelected") {
            return Ok(());
        }
        let can = at.actions();
        if let Some(a) = ["AXPress", "AXPick", "AXConfirm", "AXOpen", "AXShowMenu"].iter().find(|a| can.iter().any(|c| c == *a)) {
            return at.act(a);
        }
        if at.set_on("AXFocused") {
            return Ok(());
        }
        bail!("Ese elemento no se puede apretar")
    }

    fn write(&mut self, app: &App, at: Option<&Element>, text: &str, replace: bool) -> Result<()> {
        let root = Element::app(app.pid);
        if let Some(at) = at {
            at.set_on("AXFocused");
            if replace && at.can_set("AXValue") && at.set_text("AXValue", text) && same(&at.text("AXValue"), text) {
                return Ok(());
            }
        }
        let target = at.cloned().or_else(|| root.element("AXFocusedUIElement"));
        if replace {
            root.set_on("AXFrontmost");
            std::thread::sleep(Duration::from_millis(120));
            input::key(Some(app.pid), "a", &["command".into()])?;
            std::thread::sleep(Duration::from_millis(80));
        }
        // Un programa puede decir que sí y no hacer nada: vale si el texto cambió.
        if let Some(t) = target.filter(|t| t.can_set("AXSelectedText")) {
            let before = t.text("AXValue");
            if t.set_text("AXSelectedText", text) {
                std::thread::sleep(Duration::from_millis(150));
                if text.is_empty() || t.text("AXValue") != before {
                    return Ok(());
                }
            }
        }
        root.set_on("AXFrontmost");
        std::thread::sleep(Duration::from_millis(150));
        input::write(Some(app.pid), text)
    }

    fn key(&mut self, app: &App, key: &str, with: &[String]) -> Result<()> {
        let root = Element::app(app.pid);
        root.set_on("AXFrontmost");
        std::thread::sleep(Duration::from_millis(120));
        // El cuadro de abrir y guardar es de otro proceso: solo le llega lo que va al programa de adelante.
        let front = NSRunningApplication::runningApplicationWithProcessIdentifier(app.pid).is_some_and(|a| a.isActive());
        input::key((!front).then_some(app.pid), key, with)
    }

    fn focused(&mut self, app: &App) -> Kind {
        let Some(at) = Element::app(app.pid).element("AXFocusedUIElement") else { return Kind::Plain };
        // Alcanza con que algo de lo que lo contiene sea el chat o una terminal.
        std::iter::successors(Some(at), |e| e.element("AXParent")).take(MAX_DEPTH).map(|e| {
            let v = e.many(ATTRS);
            kind(&Raw::of(&v))
        }).find(|k| *k != Kind::Plain).unwrap_or_default()
    }

    fn title(&mut self, app: &App) -> String {
        window(&Element::app(app.pid)).map(|w| w.text("AXTitle")).unwrap_or_default()
    }

    fn default_button(&mut self, app: &App) -> String {
        let root = Element::app(app.pid);
        let window = root.element("AXFocusedWindow");
        let sheet = window.as_ref().and_then(|w| w.elements("AXChildren").into_iter().find(|c| c.text("AXRole") == "AXSheet"));
        sheet.or(window).and_then(|w| w.element("AXDefaultButton")).map(|b| b.text("AXTitle")).unwrap_or_default()
    }
}

fn app(a: &NSRunningApplication) -> Option<App> {
    Some(App { name: a.localizedName()?.to_string(), id: a.bundleIdentifier().map(|s| s.to_string()).unwrap_or_default(), pid: a.processIdentifier(), front: a.isActive() })
}

/// Al escribir, algunos programas cambian los saltos de renglón.
fn same(a: &str, b: &str) -> bool {
    let clean = |s: &str| s.replace("\r\n", "\n").replace('\r', "\n");
    clean(a) == clean(b)
}

fn window(root: &Element) -> Option<Element> {
    root.element("AXFocusedWindow").or_else(|| root.element("AXMainWindow")).or_else(|| root.elements("AXWindows").into_iter().next())
}

/// Lo que se pide de cada elemento.
struct Raw {
    role: String,
    subrole: String,
    title: String,
    about: String,
    value: String,
    checked: Option<bool>,
    enabled: bool,
    focused: bool,
    selected: bool,
    placeholder: String,
    children: Vec<Element>,
    expanded: Option<bool>,
    classes: Vec<String>,
    help: String,
}

impl Raw {
    fn of(v: &[Option<core_foundation::base::CFType>]) -> Self {
        let text = |i: usize| v[i].as_ref().map(ax::text).unwrap_or_default();
        let on = |i: usize| v[i].as_ref().and_then(ax::on);
        let list = |i: usize| v[i].as_ref().map(ax::elements).unwrap_or_default();
        Raw {
            role: text(0), subrole: text(1), title: text(2), about: text(3), value: text(4), checked: on(4), enabled: on(5).unwrap_or(true), focused: on(6).unwrap_or(false), selected: on(7).unwrap_or(false),
            placeholder: text(8), children: list(9), expanded: on(10), classes: v[11].as_ref().map(ax::texts).unwrap_or_default(), help: text(12),
        }
    }
}

fn kind(r: &Raw) -> Kind {
    if r.subrole == "AXSecureTextField" {
        Kind::Password
    } else if r.role == "AXWebArea" && (r.title.starts_with("Kravn") || r.about.starts_with("Kravn")) {
        Kind::Kravn
    } else if r.classes.iter().any(|c| c.starts_with("xterm")) {
        Kind::Terminal
    } else {
        Kind::Plain
    }
}

/// Cómo se llama para el modelo y si se puede usar. `None`: solo agrupa.
fn role(r: &Raw) -> Option<(&'static str, bool)> {
    Some(match r.role.as_str() {
        "AXButton" => ("botón", true),
        "AXPopUpButton" => ("lista", true),
        "AXMenuButton" => ("botón con menú", true),
        "AXCheckBox" => ("casilla", true),
        "AXRadioButton" => ("opción", true),
        "AXTextField" if r.subrole == "AXSecureTextField" => ("contraseña", true),
        "AXTextField" | "AXSearchField" => ("campo", true),
        "AXTextArea" => ("texto editable", true),
        "AXComboBox" => ("campo con lista", true),
        "AXLink" => ("enlace", true),
        "AXMenuItem" => ("opción de menú", true),
        "AXSlider" => ("control", true),
        "AXIncrementor" => ("flechas", true),
        "AXDisclosureTriangle" => ("desplegar", true),
        "AXRow" => ("fila", true),
        "AXColorWell" => ("color", true),
        "AXStaticText" => ("texto", false),
        "AXHeading" => ("título", false),
        "AXSheet" => ("cuadro", false),
        "AXImage" if !r.about.is_empty() || !r.title.is_empty() => ("imagen", false),
        // Word y otros dibujan la hoja con un elemento propio.
        "AXLayoutArea" | "AXLayoutItem" | "AXUnknown" if !r.value.is_empty() => ("documento", true),
        "AXCell" if !r.value.is_empty() || !r.title.is_empty() => ("celda", true),
        "AXGroup" if !r.about.is_empty() && r.children.is_empty() => ("grupo", true),
        _ => return None,
    })
}

fn walk(root: &Element) -> Result<Window<Element>> {
    let window = window(root).context("Ese programa no tiene ninguna ventana abierta")?;
    let title = window.text("AXTitle");
    let others = root.elements("AXWindows").into_iter().filter(|w| *w != window).map(|w| w.text("AXTitle")).filter(|t| !t.is_empty()).collect();
    let mut found = Window { title, others, nodes: vec![], cut: false };
    let mut seen = 0;
    down(&window, 0, 0, Kind::Plain, &mut found, &mut seen, Instant::now());
    Ok(found)
}

fn down(at: &Element, depth: usize, level: usize, inside: Kind, out: &mut Window<Element>, seen: &mut usize, start: Instant) {
    *seen += 1;
    if *seen > MAX_NODES || start.elapsed() > MAX_TIME || level > MAX_DEPTH {
        out.cut = true;
        return;
    }
    let raw = Raw::of(&at.many(ATTRS));
    let kind = if inside == Kind::Plain { kind(&raw) } else { inside };
    let mut depth = depth;
    if let Some((role, active)) = role(&raw) {
        let name = called(at, &raw, active);
        // Word dice que su hoja está desactivada, y se puede escribir.
        let page = raw.role == "AXTextArea";
        let enabled = raw.enabled || page;
        let mut state = vec![];
        let on = raw.checked.or(matches!(raw.role.as_str(), "AXCheckBox" | "AXRadioButton").then_some(raw.value == "1"));
        if matches!(raw.role.as_str(), "AXCheckBox" | "AXRadioButton") {
            state.push(if on == Some(true) { "marcada" } else { "sin marcar" });
        }
        if !enabled { state.push("desactivado") }
        if raw.focused { state.push("con el cursor") }
        if raw.selected { state.push("elegido") }
        if let Some(open) = raw.expanded.filter(|_| !page) { state.push(if open { "abierto" } else { "cerrado" }) }
        let value = if matches!(raw.role.as_str(), "AXCheckBox" | "AXRadioButton" | "AXDisclosureTriangle" | "AXButton") { String::new() } else { raw.value.clone() };
        // Un texto vacío no dice nada.
        if active || !name.is_empty() || !value.is_empty() {
            out.nodes.push(Node { depth, role, name, value, state, active: active && enabled, kind, handle: at.clone() });
            depth += 1;
        }
    }
    // De una tabla larga, solo lo que está a la vista.
    let children = match raw.role.as_str() {
        "AXTable" | "AXOutline" => Some(at.elements("AXVisibleRows")).filter(|v| !v.is_empty()).unwrap_or(raw.children),
        "AXList" | "AXTextArea" => Some(at.elements("AXVisibleChildren")).filter(|v| !v.is_empty()).unwrap_or(raw.children),
        _ => raw.children,
    };
    for c in &children {
        down(c, depth, level + 1, kind, out, seen, start);
        if out.cut {
            break;
        }
    }
}

fn called(at: &Element, raw: &Raw, active: bool) -> String {
    let own = [&raw.title, &raw.about, &raw.placeholder, &raw.help].into_iter().find(|t| !t.trim().is_empty()).cloned();
    // Un campo suele tener su nombre en un texto de al lado.
    let near = || at.element("AXTitleUIElement").map(|t| { let v = t.text("AXValue"); if v.is_empty() { t.text("AXTitle") } else { v } });
    own.or_else(|| near().filter(|_| active)).unwrap_or_default()
}

fn item(at: &Element) -> Node<Element> {
    let v = at.many(&["AXTitle", "AXEnabled", "AXMenuItemMarkChar"]);
    let text = |i: usize| v[i].as_ref().map(ax::text).unwrap_or_default();
    let enabled = v[1].as_ref().and_then(ax::on).unwrap_or(true);
    let mut state = vec![];
    if !enabled { state.push("desactivado") }
    if !text(2).is_empty() { state.push("marcado") }
    Node { depth: 0, role: "opción de menú", name: text(0), value: String::new(), state, active: enabled, kind: Kind::Plain, handle: at.clone() }
}
