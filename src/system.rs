//! Lo que cada sistema tiene que saber hacer. Lo demás (permisos, reglas, textos) no depende del sistema.

use std::path::Path;

use anyhow::Result;

/// Un programa abierto.
#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub name: String,
    /// El que no cambia con el idioma: en la Mac, `com.microsoft.Word`.
    pub id: String,
    pub pid: i32,
    pub front: bool,
}

/// Un botón, un campo o un texto de una ventana.
#[derive(Debug, Clone)]
pub struct Node<H> {
    pub depth: usize,
    pub role: &'static str,
    pub name: String,
    pub value: String,
    pub state: Vec<&'static str>,
    /// Se puede apretar, elegir o completar.
    pub active: bool,
    pub kind: Kind,
    pub handle: H,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Kind {
    #[default]
    Plain,
    /// La escribe el usuario.
    Password,
    /// Una terminal adentro de otro programa: lo que se escribe es un comando.
    Terminal,
    /// El chat de Kravn: desde ahí se podría aprobar solo.
    Kravn,
}

#[derive(Debug, Clone)]
pub struct Window<H> {
    pub title: String,
    pub others: Vec<String>,
    pub nodes: Vec<Node<H>>,
    /// Era demasiado grande: falta una parte.
    pub cut: bool,
}

pub trait System: Send + 'static {
    type Handle: Clone + Send;

    /// `Err` dice qué permiso del sistema falta y cómo darlo.
    fn ready(&mut self) -> Result<()>;
    fn apps(&mut self) -> Vec<App>;
    /// Uno instalado: su nombre y su identificador.
    fn installed(&mut self, name: &str) -> Option<(String, String)>;
    /// Lo abre, o lo trae adelante, y espera a que esté listo.
    fn open(&mut self, id: &str, file: Option<&Path>) -> Result<App>;
    fn read(&mut self, app: &App) -> Result<Window<Self::Handle>>;
    /// Las opciones de un menú, o los menús si `path` está vacío.
    fn menu(&mut self, app: &App, path: &[String]) -> Result<Vec<Node<Self::Handle>>>;
    /// Cómo se llama ahora: pudo cambiar desde que se leyó.
    fn name(&mut self, at: &Self::Handle) -> String;
    fn press(&mut self, at: &Self::Handle) -> Result<()>;
    /// Sin `at`, donde está el cursor.
    fn write(&mut self, app: &App, at: Option<&Self::Handle>, text: &str, replace: bool) -> Result<()>;
    fn key(&mut self, app: &App, key: &str, with: &[String]) -> Result<()>;
    /// Qué es lo que tiene el cursor.
    fn focused(&mut self, app: &App) -> Kind;
    /// El título de la ventana que tiene adelante.
    fn title(&mut self, app: &App) -> String;
    /// El botón que se aprieta con Enter.
    fn default_button(&mut self, app: &App) -> String;
}
