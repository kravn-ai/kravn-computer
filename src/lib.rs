//! Deja que un modelo use los programas de la computadora. Lo que toca la pantalla corre adentro de la app de Kravn,
//! que es la que tiene el permiso del sistema; cada conversación le habla por un socket (`mcp.rs`).

#[cfg(feature = "app")]
pub mod desk;
#[cfg(all(feature = "app", target_os = "macos"))]
pub mod mac;
pub mod mcp;
#[cfg(feature = "app")]
pub mod rules;
#[cfg(feature = "app")]
pub mod serve;
#[cfg(feature = "app")]
pub mod system;

/// Donde atiende la app. `data`: la carpeta de Kravn.
pub fn socket(data: &std::path::Path) -> std::path::PathBuf {
    data.join("computer/s")
}
