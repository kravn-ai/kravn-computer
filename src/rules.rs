//! Lo que nunca se puede tocar, lo que se controla como un comando y lo que se confirma.

use std::path::Path;

/// Kravn se aprobaría solo; los demás guardan claves o piden la contraseña de la Mac.
const FORBIDDEN: &[&str] = &[
    "com.addlayer.kravn",
    "com.1password", "com.agilebits", "com.bitwarden", "org.keepassxc", "com.keepassium", "com.strongbox", "com.markmcguill.strongbox", "com.dashlane", "com.lastpass", "in.sinew.enpass", "me.proton.pass", "com.nordpass",
    "com.apple.passwords", "com.apple.keychainaccess",
    "com.apple.securityagent", "com.apple.localauthentication", "com.apple.coreautha", "com.apple.usernotificationcenter", "com.apple.accessibility.universalaccessauthwarn", "com.apple.loginwindow",
];

/// Ejecutan lo que se escribe en ellos.
const TERMINALS: &[&str] = &[
    "com.apple.terminal", "com.googlecode.iterm2", "com.mitchellh.ghostty", "dev.warp", "net.kovidgoyal.kitty", "org.alacritty", "io.alacritty", "com.github.wez.wezterm", "co.zeit.hyper", "org.tabby", "com.raphaelamorim.rio",
];

/// También ejecutan, pero no son una terminal que se pueda controlar comando por comando.
const RUNNERS: &[&str] = &["com.apple.scripteditor2", "com.apple.automator", "com.apple.shortcuts"];

/// Tienen adentro el chat de Kravn, con sus botones y atajos para aprobar, y una terminal.
const EDITORS: &[&str] = &["com.microsoft.vscode", "com.rokartur.rscode", "com.vscodium", "com.todesktop.230313mzl4w4u92", "com.exafunction.windsurf", "com.google.antigravity"];

const SETTINGS: &str = "com.apple.systempreferences";

/// Las secciones de los ajustes de la Mac que cambian la seguridad, en los idiomas de Kravn.
const SECURITY: &[&str] = &[
    "privacidad y seguridad", "privacy & security", "privacidade e segurança", "confidentialité et sécurité", "datenschutz & sicherheit", "datenschutz und sicherheit", "privacy e sicurezza", "プライバシーとセキュリティ", "개인정보 보호 및 보안", "隐私与安全性",
    "конфиденциальность и безопасность", "приватність і безпека", "prywatność i ochrona", "privasi & keamanan",
    "touch id", "usuarios y grupos", "users & groups", "contraseñas", "passwords", "pantalla bloqueada", "lock screen",
];

/// Lo que después no se puede deshacer: enviar, comprar, borrar, reemplazar.
const RISKY: &[&str] = &[
    "enviar", "mandar", "send", "envoyer", "senden", "invia", "送信", "보내기", "发送", "отправить", "надіслати", "wyślij", "kirim",
    "eliminar", "borrar", "delete", "erase", "remove", "supprimer", "effacer", "löschen", "elimina", "cancella", "excluir", "apagar", "削除", "삭제", "删除", "удалить", "стереть", "видалити", "usuń", "hapus",
    "papelera", "trash", "corbeille", "papierkorb", "cestino", "lixo", "lixeira", "ゴミ箱", "휴지통", "废纸篓", "корзин", "кошик", "kosz", "tong sampah",
    "comprar", "buy", "purchase", "acheter", "kaufen", "acquista", "購入", "구매", "购买", "купить", "купити", "kup", "beli",
    "pagar", "pay", "payer", "bezahlen", "paga", "支払", "결제", "支付", "оплатить", "сплатити", "zapłać", "bayar",
    "reemplazar", "replace", "remplacer", "ersetzen", "sostituisci", "substituir", "置き換え", "대치", "替换", "заменить", "замінити", "zastąp", "ganti",
    "no guardar", "don't save", "don’t save", "ne pas enregistrer", "nicht sichern", "nicht speichern", "non salvare", "não salvar", "保存しない", "저장 안 함", "不存储", "не сохранять", "не зберігати", "nie zachowuj", "jangan simpan",
    "publicar", "publish", "post", "transferir", "transfer", "desinstalar", "uninstall", "restablecer", "reset", "formatear", "format disk",
];

#[derive(Debug, PartialEq)]
pub enum Place {
    Free,
    Forbidden,
    Terminal,
    Runner,
    Editor,
}

pub fn place(id: &str) -> Place {
    let id = id.to_lowercase();
    let any = |list: &[&str]| list.iter().any(|p| id.strip_prefix(p).is_some_and(|rest| rest.is_empty() || !rest.starts_with(|c: char| c.is_ascii_lowercase())));
    if id.is_empty() || any(FORBIDDEN) {
        Place::Forbidden
    } else if any(TERMINALS) {
        Place::Terminal
    } else if any(RUNNERS) {
        Place::Runner
    } else if any(EDITORS) {
        Place::Editor
    } else {
        Place::Free
    }
}

/// Una ventana de los ajustes de la Mac que cambia quién puede entrar o qué puede hacer cada programa.
pub fn secure_window(id: &str, title: &str) -> bool {
    let title = title.to_lowercase();
    id.eq_ignore_ascii_case(SETTINGS) && SECURITY.iter().any(|s| title.contains(s))
}

/// `label` nombra algo que no se deshace. Busca palabras enteras: «Pagar» sí, «Página» no.
pub fn risky(label: &str) -> bool {
    let label = label.to_lowercase();
    RISKY.iter().any(|word| {
        label.match_indices(word).any(|(at, w)| {
            let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphabetic());
            // Sin espacios entre palabras, o una raíz que cambia de terminación.
            let loose = !word.is_ascii() && word.chars().any(|c| c as u32 > 0x3000) || matches!(*word, "корзин" | "кошик");
            loose || (edge(label[..at].chars().next_back()) && edge(label[at + w.len()..].chars().next()))
        })
    })
}

/// Atajos que envían o borran sin apretar ningún botón.
pub fn risky_key(key: &str, with: &[String]) -> bool {
    let command = with.iter().any(|w| matches!(w.as_str(), "command" | "control"));
    command && matches!(key.to_lowercase().as_str(), "delete" | "backspace" | "enter" | "return") || (command && with.iter().any(|w| w == "shift") && key.eq_ignore_ascii_case("d"))
}

/// En una terminal: frenar o salir. Con las demás teclas se podría correr algo sin que pase por los permisos.
pub fn key_in_terminal(key: &str, with: &[String]) -> bool {
    (with == ["control"] && key.eq_ignore_ascii_case("c")) || (with.is_empty() && matches!(key.to_lowercase().as_str(), "escape" | "q" | "space" | "pageup" | "pagedown"))
}

/// Abrirlo sería ejecutarlo.
pub fn runs(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let kind = file.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    matches!(kind.as_str(), "app" | "command" | "tool" | "sh" | "zsh" | "bash" | "scpt" | "scptd" | "applescript" | "workflow" | "action" | "shortcut" | "pkg" | "mpkg" | "dmg" | "terminal" | "jar" | "py" | "rb" | "pl" | "mobileconfig" | "prefpane" | "webloc" | "inetloc" | "fileloc")
        || file.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Un comando entero en un renglón: así el usuario ve todo lo que se va a correr.
pub fn command(text: &str) -> Result<&str, &'static str> {
    let text = text.trim();
    if text.is_empty() {
        Err("Falta el comando")
    } else if text.chars().any(char::is_control) {
        Err("El comando tiene que ir en un solo renglón")
    } else if text.ends_with('\\') {
        Err("El comando está incompleto: termina en \\")
    } else {
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_each_program() {
        for id in ["com.addlayer.kravn", "com.addlayer.kravn.dev", "com.1password.1password", "org.keepassxc.keepassxc", "com.apple.Passwords", "com.apple.SecurityAgent", ""] {
            assert_eq!(place(id), Place::Forbidden, "{id}");
        }
        for id in ["com.apple.Terminal", "com.mitchellh.ghostty", "dev.warp.Warp-Stable"] {
            assert_eq!(place(id), Place::Terminal, "{id}");
        }
        assert_eq!(place("com.apple.ScriptEditor2"), Place::Runner);
        assert_eq!((place("com.microsoft.VSCode"), place("com.rokartur.rscode")), (Place::Editor, Place::Editor));
        for id in ["com.microsoft.Word", "com.apple.TextEdit", "com.apple.systempreferences", "com.addlayer.kravnotra"] {
            assert_eq!(place(id), Place::Free, "{id}");
        }
    }

    #[test]
    fn security_settings_are_out_but_the_wallpaper_is_not() {
        assert!(secure_window("com.apple.systempreferences", "Privacidad y seguridad"));
        assert!(!secure_window("com.apple.systempreferences", "Fondo de pantalla"));
        assert!(!secure_window("com.microsoft.Word", "Privacidad y seguridad"));
    }

    #[test]
    fn asks_before_what_cannot_be_undone() {
        for l in ["Enviar", "Enviar ahora", "Delete", "Mover a la papelera", "Vaciar papelera…", "No guardar", "Don’t Save", "Pagar $ 100", "削除する", "Очистить корзину", "Archivo > Reemplazar"] {
            assert!(risky(l), "{l}");
        }
        for l in ["Página", "Guardar", "Cancelar", "Payload", "Postre", "Nuevo documento", "Copiar"] {
            assert!(!risky(l), "{l}");
        }
        assert!(risky_key("Delete", &["command".into()]) && !risky_key("Delete", &[]) && !risky_key("s", &["command".into()]));
    }

    #[test]
    fn a_terminal_only_takes_whole_commands() {
        assert_eq!(command("  brew update "), Ok("brew update"));
        for c in ["", "a\nb", "a\rb", "rm \\"] {
            assert!(command(c).is_err(), "{c:?}");
        }
        assert!(key_in_terminal("c", &["control".into()]) && !key_in_terminal("Enter", &[]) && !key_in_terminal("Up", &[]));
        assert!(key_in_terminal("q", &[]) && !key_in_terminal("r", &["control".into()]));
    }

    #[test]
    fn opening_is_not_running() {
        let dir = tempfile::tempdir().unwrap();
        let file = |n: &str| dir.path().join(n);
        std::fs::write(file("a.docx"), "").unwrap();
        assert!(!runs(&file("a.docx")) && runs(&file("b.command")) && runs(&file("c.SH")));
        assert!(runs(Path::new("/bin/ls")));
    }
}
