use super::*;
use crate::system::Window;

#[derive(Default)]
struct Fake {
    done: Arc<Mutex<Vec<String>>>,
    focus: Kind,
    title: String,
    button: String,
    /// Lo que pasó a decir cada botón después de leerlo.
    renamed: Arc<Mutex<Option<String>>>,
}

fn app(name: &str, id: &str, pid: i32) -> App {
    App { name: name.into(), id: id.into(), pid, front: pid == 1 }
}

fn node(role: &'static str, name: &str, kind: Kind) -> Node<String> {
    Node { depth: 0, role, name: name.into(), value: if kind == Kind::Password { "secreta".into() } else { String::new() }, state: vec![], active: true, kind, handle: name.into() }
}

impl System for Fake {
    type Handle = String;
    fn ready(&mut self) -> Result<()> { Ok(()) }
    fn apps(&mut self) -> Vec<App> {
        vec![app("Microsoft Word", "com.microsoft.Word", 1), app("Terminal", "com.apple.Terminal", 2), app("KeePassXC", "org.keepassxc.keepassxc", 3), app("Ajustes del Sistema", "com.apple.systempreferences", 4), app("RSCode", "com.rokartur.rscode", 5)]
    }
    fn installed(&mut self, name: &str) -> Option<(String, String)> { (name == "Excel").then(|| ("Microsoft Excel".into(), "com.microsoft.Excel".into())) }
    fn open(&mut self, id: &str, _: Option<&Path>) -> Result<App> {
        self.done.lock().unwrap().push(format!("abrir {id}"));
        Ok(self.apps().into_iter().find(|a| a.id == id).unwrap_or(app("Microsoft Excel", id, 9)))
    }
    fn read(&mut self, app: &App) -> Result<Window<String>> {
        let mut nodes = vec![node("botón", "Guardar", Kind::Plain), node("botón", "Eliminar", Kind::Plain), node("campo", "Clave", Kind::Password), node("botón", "Permitir", Kind::Kravn)];
        if app.pid == 2 {
            nodes = vec![Node { value: format!("$ {}", self.done.lock().unwrap().join(" ")), active: false, ..node("texto", "", Kind::Plain) }];
        }
        Ok(Window { title: "Carta".into(), others: vec![], nodes, cut: false })
    }
    fn menu(&mut self, _: &App, path: &[String]) -> Result<Vec<Node<String>>> {
        Ok(match path {
            [] => vec![node("menú", "Archivo", Kind::Plain)],
            [_] => vec![node("opción", "Guardar como…", Kind::Plain), node("opción", "Eliminar", Kind::Plain)],
            [_, b, ..] => vec![node("opción", if plain(b) == "eliminar" { "Eliminar" } else { "Guardar como…" }, Kind::Plain)],
        })
    }
    fn name(&mut self, at: &String) -> String { self.renamed.lock().unwrap().clone().unwrap_or(at.clone()) }
    fn press(&mut self, at: &String) -> Result<()> { self.done.lock().unwrap().push(format!("apretar {at}")); Ok(()) }
    fn write(&mut self, _: &App, at: Option<&String>, text: &str, _: bool) -> Result<()> { self.done.lock().unwrap().push(format!("escribir {}{text}", at.map_or(String::new(), |a| format!("en {a}: ")))); Ok(()) }
    fn key(&mut self, _: &App, key: &str, with: &[String]) -> Result<()> { self.done.lock().unwrap().push(format!("tecla {}{key}", with.concat())); Ok(()) }
    fn focused(&mut self, _: &App) -> Kind { self.focus }
    fn title(&mut self, _: &App) -> String { self.title.clone() }
    fn default_button(&mut self, _: &App) -> String { self.button.clone() }
}

/// Contesta siempre lo mismo a cada clase de pregunta y anota lo que se preguntó.
struct Says { app: Value, other: Value, asked: Arc<Mutex<Vec<String>>> }

impl Ask for Says {
    fn ask(&self, method: &str, params: Value) -> Option<Value> {
        let own = if params["own"] == true { " own" } else { "" };
        self.asked.lock().unwrap().push(format!("{method}{own} {}", params["detail"].as_str().or(params["command"].as_str()).or(params["questions"][0]["question"].as_str()).unwrap_or_default()));
        Some(if method == "kravn/question" { self.app.clone() } else { self.other.clone() })
    }
}

type Seen = Arc<Mutex<Vec<String>>>;

fn start(fake: Fake, app: Value, other: Value) -> (Arc<Desk<Fake>>, Session<Fake>, Seen, Seen) {
    let (done, asked) = (fake.done.clone(), Seen::default());
    let desk = Desk::new(fake, |t| t.into());
    let session = desk.session(Box::new(Says { app, other, asked: asked.clone() }));
    (desk, session, done, asked)
}

fn yes() -> Value { json!([["En esta conversación"]]) }

fn fails<S: System>(s: &mut Session<S>, tool: &str, args: Value, why: &str) {
    let e = s.call(tool, &args).unwrap_err().to_string();
    assert!(e.contains(why), "{tool}: {e}");
}

#[test]
fn asks_once_for_each_program_and_again_when_stopped() {
    let (desk, mut s, done, asked) = start(Fake::default(), yes(), json!(true));
    let text = s.call("computer_read", &json!({"app": "word"})).unwrap();
    assert!(text.contains("[e1] botón «Guardar»") && !text.contains("secreta") && !text.contains("[e4]"), "{text}");
    s.call("computer_press", &json!({"app": "Word", "ref": "e1"})).unwrap();
    assert_eq!(*asked.lock().unwrap(), ["kravn/question ¿Kravn puede usar Microsoft Word?"]);
    assert_eq!(*done.lock().unwrap(), ["apretar Guardar"]);
    assert_eq!(desk.status().as_deref(), Some("Kravn está usando Microsoft Word"));
    desk.stop();
    fails(&mut s, "computer_press", json!({"app": "Word", "ref": "e1"}), "frenó");
    fails(&mut s, "computer_press", json!({"app": "Word", "ref": "e1"}), "no es de la última lectura");
    assert_eq!(asked.lock().unwrap().len(), 2);
}

#[test]
fn without_permission_nothing_happens() {
    for answer in [json!([["No"]]), Value::Null, json!([["cualquiera"]])] {
        let (_, mut s, done, _) = start(Fake::default(), answer, json!(true));
        fails(&mut s, "computer_read", json!({"app": "Word"}), "no lo permitió");
        fails(&mut s, "computer_open", json!({"app": "Excel"}), "no lo permitió");
        assert!(done.lock().unwrap().is_empty());
    }
}

#[test]
fn what_is_forbidden_is_not_even_asked() {
    let (_, mut s, done, asked) = start(Fake { title: "Privacidad y seguridad".into(), ..Fake::default() }, json!("once"), json!(true));
    fails(&mut s, "computer_read", json!({"app": "KeePassXC"}), "no puede usar");
    fails(&mut s, "computer_read", json!({"app": "RSCode"}), "editores de código");
    assert!(asked.lock().unwrap().is_empty());
    fails(&mut s, "computer_read", json!({"app": "Ajustes del Sistema"}), "ajustes de seguridad");
    fails(&mut s, "computer_open", json!({"app": "Word", "file": "/bin/ls"}), "sería ejecutarlo");
    assert!(done.lock().unwrap().is_empty());
}

#[test]
fn what_cannot_be_undone_is_confirmed() {
    let (_, mut s, done, asked) = start(Fake { button: "Enviar".into(), ..Fake::default() }, json!("once"), json!(false));
    s.call("computer_read", &json!({"app": "Word"})).unwrap();
    fails(&mut s, "computer_press", json!({"app": "Word", "ref": "e2"}), "no lo permitió");
    fails(&mut s, "computer_press", json!({"app": "Word", "ref": "e1", "final": true}), "no lo permitió");
    fails(&mut s, "computer_menu", json!({"app": "Word", "path": ["Archivo", "Eliminar"]}), "no lo permitió");
    fails(&mut s, "computer_key", json!({"app": "Word", "key": "Enter"}), "no lo permitió");
    assert!(done.lock().unwrap().is_empty());
    assert_eq!(asked.lock().unwrap().iter().filter(|a| a.starts_with("kravn/confirm own ")).count(), 4);
    assert_eq!(s.call("computer_menu", &json!({"app": "Word", "path": ["Archivo"]})).unwrap(), "Guardar como…\nEliminar");
    s.call("computer_menu", &json!({"app": "Word", "path": ["Archivo", "guardar como"]})).unwrap();
    assert_eq!(*done.lock().unwrap(), ["apretar Guardar como…"]);
}

#[test]
fn passwords_and_the_chat_are_the_users() {
    for (focus, why) in [(Kind::Password, "contraseñas"), (Kind::Kravn, "chat de Kravn"), (Kind::Terminal, "terminal")] {
        let (_, mut s, done, _) = start(Fake { focus, ..Fake::default() }, yes(), json!(true));
        fails(&mut s, "computer_write", json!({"app": "Word", "text": "x"}), why);
        fails(&mut s, "computer_key", json!({"app": "Word", "key": "Enter"}), why);
        assert!(done.lock().unwrap().is_empty());
    }
    let (_, mut s, _, _) = start(Fake::default(), yes(), json!(true));
    s.call("computer_read", &json!({"app": "Word"})).unwrap();
    fails(&mut s, "computer_write", json!({"app": "Word", "text": "x", "ref": "e3"}), "contraseñas");
}

#[test]
fn a_terminal_command_goes_through_the_permissions() {
    let (_, mut s, done, asked) = start(Fake::default(), yes(), json!({"denied": "Lo prohíbe una regla"}));
    fails(&mut s, "computer_command", json!({"command": "rm -rf x"}), "Lo prohíbe una regla");
    fails(&mut s, "computer_write", json!({"app": "Terminal", "text": "rm -rf x\n"}), "computer_command");
    fails(&mut s, "computer_key", json!({"app": "Terminal", "key": "Enter"}), "solo se puede frenar");
    fails(&mut s, "computer_command", json!({"command": "a\nb"}), "un solo renglón");
    assert!(done.lock().unwrap().is_empty());
    assert_eq!(asked.lock().unwrap()[1], "kravn/command rm -rf x");

    let (_, mut s, done, _) = start(Fake::default(), yes(), json!(true));
    let text = s.call("computer_command", &json!({"command": "ls"})).unwrap();
    assert!(text.contains("La terminal muestra:"), "{text}");
    assert_eq!(*done.lock().unwrap(), ["abrir com.apple.Terminal", "tecla commandn", "tecla controle", "tecla controlu", "escribir ls", "tecla Enter"]);
}

#[test]
fn one_conversation_at_a_time() {
    let (desk, mut a, _, _) = start(Fake::default(), yes(), json!(true));
    a.call("computer_read", &json!({"app": "Word"})).unwrap();
    let mut b = desk.session(Box::new(Says { app: yes(), other: json!(true), asked: Seen::default() }));
    fails(&mut b, "computer_read", json!({"app": "Word"}), "Otra conversación");
    drop(a);
    b.call("computer_read", &json!({"app": "Word"})).unwrap();
}

#[test]
fn a_reference_lasts_until_something_changes() {
    let renamed = Arc::new(Mutex::new(None));
    let (_, mut s, done, _) = start(Fake { renamed: renamed.clone(), ..Fake::default() }, yes(), json!(true));
    // Dos lecturas seguidas: sirven las referencias de las dos.
    s.call("computer_read", &json!({"app": "Word"})).unwrap();
    s.call("computer_read", &json!({"app": "Word", "search": "guardar"})).unwrap();
    // El botón pasó a decir otra cosa: no es lo que eligió el modelo.
    *renamed.lock().unwrap() = Some("Enviar".into());
    fails(&mut s, "computer_press", json!({"app": "Word", "ref": "e1"}), "ahora dice «Enviar»");
    *renamed.lock().unwrap() = None;
    s.call("computer_press", &json!({"app": "Word", "ref": "e1"})).unwrap();
    assert_eq!(*done.lock().unwrap(), ["apretar Guardar"]);
    s.call("computer_read", &json!({"app": "Word"})).unwrap();
    fails(&mut s, "computer_press", json!({"app": "Word", "ref": "e1"}), "no es de la última lectura");
}
