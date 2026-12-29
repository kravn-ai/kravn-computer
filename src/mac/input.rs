//! El teclado: teclas y texto para un programa, sin pasar por lo que el usuario tenga adelante.

use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation, CGKeyCode};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

fn code(key: &str) -> Option<CGKeyCode> {
    let key = key.to_lowercase();
    Some(match key.as_str() {
        "enter" | "return" => 36, "escape" | "esc" => 53, "tab" => 48, "space" | " " => 49, "backspace" => 51, "delete" => 117,
        "up" | "arrowup" => 126, "down" | "arrowdown" => 125, "left" | "arrowleft" => 123, "right" | "arrowright" => 124,
        "home" => 115, "end" => 119, "pageup" => 116, "pagedown" => 121,
        "f1" => 122, "f2" => 120, "f3" => 99, "f4" => 118, "f5" => 96, "f6" => 97, "f7" => 98, "f8" => 100, "f9" => 101, "f10" => 109, "f11" => 103, "f12" => 111,
        "a" => 0, "s" => 1, "d" => 2, "f" => 3, "h" => 4, "g" => 5, "z" => 6, "x" => 7, "c" => 8, "v" => 9, "b" => 11, "q" => 12, "w" => 13, "e" => 14, "r" => 15, "y" => 16, "t" => 17,
        "1" => 18, "2" => 19, "3" => 20, "4" => 21, "6" => 22, "5" => 23, "=" => 24, "9" => 25, "7" => 26, "-" => 27, "8" => 28, "0" => 29, "]" => 30, "o" => 31, "u" => 32, "[" => 33, "i" => 34, "p" => 35,
        "l" => 37, "j" => 38, "k" => 40, ";" => 41, "," => 43, "/" => 44, "n" => 45, "m" => 46, "." => 47,
        _ => return None,
    })
}

fn flags(with: &[String]) -> Result<CGEventFlags> {
    with.iter().try_fold(CGEventFlags::CGEventFlagNull, |all, w| {
        Ok(all | match w.as_str() {
            "command" => CGEventFlags::CGEventFlagCommand,
            "shift" => CGEventFlags::CGEventFlagShift,
            "option" => CGEventFlags::CGEventFlagAlternate,
            "control" => CGEventFlags::CGEventFlagControl,
            other => bail!("No existe la tecla {other}"),
        })
    })
}

/// Hay un campo de contraseña esperando, en cualquier programa: lo que se escriba podría ir ahí.
fn check() -> Result<()> {
    if unsafe { IsSecureEventInputEnabled() } != 0 {
        bail!("Hay una contraseña por escribir en la pantalla. La escribe el usuario: pedíselo y esperá.");
    }
    Ok(())
}

/// `pid`: a ese programa. Sin él, al que está adelante.
fn send(pid: Option<i32>, code: CGKeyCode, flags: CGEventFlags, text: Option<&[u16]>) -> Result<()> {
    let source = CGEventSource::new(CGEventSourceStateID::Private).map_err(|_| anyhow!("macOS no dejó usar el teclado"))?;
    for down in [true, false] {
        let e = CGEvent::new_keyboard_event(source.clone(), code, down).map_err(|_| anyhow!("macOS no dejó usar el teclado"))?;
        e.set_flags(flags);
        if let Some(t) = text {
            e.set_string_from_utf16_unchecked(t);
        }
        match pid {
            Some(p) => e.post_to_pid(p),
            None => e.post(CGEventTapLocation::Session),
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    Ok(())
}

pub fn key(pid: Option<i32>, key: &str, with: &[String]) -> Result<()> {
    check()?;
    let flags = flags(with)?;
    match code(key) {
        Some(c) => send(pid, c, flags, None),
        None if with.is_empty() && key.chars().count() == 1 => write(pid, key),
        None => bail!("No conozco la tecla {key}"),
    }
}

pub fn write(pid: Option<i32>, text: &str) -> Result<()> {
    check()?;
    let none = CGEventFlags::CGEventFlagNull;
    let text = text.replace("\r\n", "\n");
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            send(pid, 36, none, None)?;
        }
        // Un evento lleva hasta 20 unidades. Sin cortar un emoji al medio.
        let mut part: Vec<u16> = vec![];
        for c in line.chars() {
            let mut two = [0; 2];
            let c = c.encode_utf16(&mut two);
            if part.len() + c.len() > 16 {
                send(pid, 0, none, Some(&part))?;
                part.clear();
            }
            part.extend_from_slice(c);
        }
        if !part.is_empty() {
            send(pid, 0, none, Some(&part))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_offered_exists() {
        for k in ["Enter", "Escape", "Tab", "Space", "Backspace", "Delete", "Up", "Down", "Left", "Right", "Home", "End", "PageUp", "PageDown", "F1", "F12"] {
            assert!(code(k).is_some(), "{k}");
        }
        for k in ('a'..='z').chain('0'..='9') {
            assert!(code(&k.to_string()).is_some(), "{k}");
        }
        assert!(flags(&["command".into(), "shift".into()]).is_ok() && flags(&["fn".into()]).is_err());
    }
}
