//! Quién está del otro lado de un socket: tiene que ser un programa firmado por el mismo equipo que esta app.
//!
//! macOS le da el permiso a la app, no a quien le pide cosas. Sin esto, cualquier programa podría hacerse pasar por
//! una conversación, contestarse que sí y usar la computadora con el permiso de Kravn.

use std::os::fd::AsRawFd;
use std::os::raw::{c_int, c_void};
use std::os::unix::net::UnixStream;

use core_foundation::base::{CFType, CFTypeRef, OSStatus, TCFType};
use core_foundation::data::CFData;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::string::{CFString, CFStringRef};

const SOL_LOCAL: c_int = 0;
/// Identifica al proceso aunque su número se vuelva a usar.
const LOCAL_PEERTOKEN: c_int = 6;
const SIGNING_INFORMATION: u32 = 1 << 1;

#[link(name = "Security", kind = "framework")]
extern "C" {
    static kSecGuestAttributeAudit: CFStringRef;
    static kSecCodeInfoTeamIdentifier: CFStringRef;
    fn SecCodeCopySelf(flags: u32, code: *mut CFTypeRef) -> OSStatus;
    fn SecCodeCopyGuestWithAttributes(host: CFTypeRef, attributes: CFDictionaryRef, flags: u32, guest: *mut CFTypeRef) -> OSStatus;
    fn SecCodeCheckValidity(code: CFTypeRef, flags: u32, requirement: CFTypeRef) -> OSStatus;
    fn SecCodeCopySigningInformation(code: CFTypeRef, flags: u32, info: *mut CFDictionaryRef) -> OSStatus;
    fn SecRequirementCreateWithString(text: CFStringRef, flags: u32, requirement: *mut CFTypeRef) -> OSStatus;
}

extern "C" {
    fn getsockopt(fd: c_int, level: c_int, name: c_int, value: *mut c_void, len: *mut u32) -> c_int;
}

/// El equipo que firmó esta app. Una sin firma de desarrollador no tiene.
pub fn team() -> Option<String> {
    unsafe {
        let me = made(|out| SecCodeCopySelf(0, out))?;
        let mut info = std::ptr::null();
        if SecCodeCopySigningInformation(me.as_CFTypeRef(), SIGNING_INFORMATION, &mut info) != 0 || info.is_null() {
            return None;
        }
        let info: CFDictionary<CFString, CFType> = CFDictionary::wrap_under_create_rule(info);
        let team = info.find(CFString::wrap_under_get_rule(kSecCodeInfoTeamIdentifier))?.downcast::<CFString>()?.to_string();
        // Va adentro de una regla: nada que la pueda cambiar.
        (!team.is_empty() && team.chars().all(|c| c.is_ascii_alphanumeric())).then_some(team)
    }
}

pub fn same_team(stream: &UnixStream) -> bool {
    team().is_some_and(|team| signed_by(stream, &format!("anchor apple generic and certificate leaf[subject.OU] = \"{team}\"")) == Some(true))
}

fn signed_by(stream: &UnixStream, rule: &str) -> Option<bool> {
    unsafe {
        let mut token = [0u8; 32];
        let mut len = token.len() as u32;
        if getsockopt(stream.as_raw_fd(), SOL_LOCAL, LOCAL_PEERTOKEN, token.as_mut_ptr().cast(), &mut len) != 0 || len != 32 {
            return None;
        }
        let who = CFDictionary::from_CFType_pairs(&[(CFString::wrap_under_get_rule(kSecGuestAttributeAudit), CFData::from_buffer(&token))]);
        let code = made(|out| SecCodeCopyGuestWithAttributes(std::ptr::null(), who.as_concrete_TypeRef(), 0, out))?;
        let rule = CFString::new(rule);
        let rule = made(|out| SecRequirementCreateWithString(rule.as_concrete_TypeRef(), 0, out))?;
        Some(SecCodeCheckValidity(code.as_CFTypeRef(), 0, rule.as_CFTypeRef()) == 0)
    }
}

unsafe fn made(f: impl FnOnce(*mut CFTypeRef) -> OSStatus) -> Option<CFType> {
    let mut out = std::ptr::null();
    (f(&mut out) == 0 && !out.is_null()).then(|| CFType::wrap_under_create_rule(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_who_is_there() {
        let (a, _b) = UnixStream::pair().unwrap();
        // Esta prueba no tiene firma de desarrollador: ni la reconoce ni confía en ella.
        assert_eq!(team(), None);
        assert!(!same_team(&a));
        assert_eq!(signed_by(&a, "anchor apple generic"), Some(false));
        assert_eq!(signed_by(&a, "! anchor apple generic"), Some(true));
        // Un programa de Apple, que sí está firmado.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s");
        let mut nc = std::process::Command::new("/usr/bin/nc").arg("-lU").arg(&path).stdout(std::process::Stdio::null()).spawn().unwrap();
        let there = (0..100).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            UnixStream::connect(&path).ok()
        });
        assert_eq!(signed_by(&there.unwrap(), "anchor apple"), Some(true));
        let _ = nc.kill();
        let _ = nc.wait();
    }
}
