//! La lista de botones y textos que macOS da de cada ventana (Accesibilidad).

use std::ffi::c_void;
use std::ptr::null;

use anyhow::{bail, Result};
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::attributed_string::{CFAttributedString, CFAttributedStringRef};
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> u8;
    fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
    fn AXUIElementCopyAttributeValue(at: CFTypeRef, name: CFStringRef, out: *mut CFTypeRef) -> i32;
    fn AXUIElementCopyMultipleAttributeValues(at: CFTypeRef, names: CFArrayRef, options: u32, out: *mut CFArrayRef) -> i32;
    fn AXUIElementSetAttributeValue(at: CFTypeRef, name: CFStringRef, value: CFTypeRef) -> i32;
    fn AXUIElementIsAttributeSettable(at: CFTypeRef, name: CFStringRef, out: *mut u8) -> i32;
    fn AXUIElementPerformAction(at: CFTypeRef, name: CFStringRef) -> i32;
    fn AXUIElementCopyActionNames(at: CFTypeRef, out: *mut CFArrayRef) -> i32;
    fn AXUIElementSetMessagingTimeout(at: CFTypeRef, seconds: f32) -> i32;
    fn CFAttributedStringGetString(s: CFAttributedStringRef) -> CFStringRef;
}

/// `ask`: macOS muestra su propio aviso para dar el permiso.
pub fn trusted(ask: bool) -> bool {
    let key = CFString::from_static_string("AXTrustedCheckOptionPrompt");
    let options = CFDictionary::from_CFType_pairs(&[(key.as_CFType(), CFBoolean::from(ask).as_CFType())]);
    unsafe { AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef()) != 0 }
}

#[derive(Clone, PartialEq)]
pub struct Element(CFType);

// macOS permite usar estos objetos desde cualquier hilo. `Desk` los usa de a uno.
unsafe impl Send for Element {}

impl Element {
    pub fn app(pid: i32) -> Self {
        let e = Element(unsafe { CFType::wrap_under_create_rule(AXUIElementCreateApplication(pid)) });
        // Un programa colgado no cuelga a Kravn.
        unsafe { AXUIElementSetMessagingTimeout(e.0.as_CFTypeRef(), 3.0) };
        e
    }

    pub fn get(&self, name: &str) -> Option<CFType> {
        let mut out = null();
        let name = CFString::new(name);
        let e = unsafe { AXUIElementCopyAttributeValue(self.0.as_CFTypeRef(), name.as_concrete_TypeRef(), &mut out) };
        (e == 0 && !out.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(out) })
    }

    /// Varios de una vez: pedirlos de a uno es muy lento.
    pub fn many(&self, names: &[&str]) -> Vec<Option<CFType>> {
        let list = CFArray::from_CFTypes(&names.iter().map(|n| CFString::new(n)).collect::<Vec<_>>());
        let mut out: CFArrayRef = null();
        let e = unsafe { AXUIElementCopyMultipleAttributeValues(self.0.as_CFTypeRef(), list.as_concrete_TypeRef(), 0, &mut out) };
        if e != 0 || out.is_null() {
            return vec![None; names.len()];
        }
        // Lo que no tiene llega como un código de error, que después no es ni texto ni lista.
        let all: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(out) };
        let mut all: Vec<_> = all.iter().map(|v| Some(v.clone())).collect();
        all.resize(names.len(), None);
        all
    }

    pub fn text(&self, name: &str) -> String {
        self.get(name).as_ref().map(text).unwrap_or_default()
    }

    pub fn element(&self, name: &str) -> Option<Element> {
        self.get(name).map(Element)
    }

    pub fn elements(&self, name: &str) -> Vec<Element> {
        self.get(name).as_ref().map(elements).unwrap_or_default()
    }

    pub fn can_set(&self, name: &str) -> bool {
        let mut out = 0;
        let name = CFString::new(name);
        unsafe { AXUIElementIsAttributeSettable(self.0.as_CFTypeRef(), name.as_concrete_TypeRef(), &mut out) == 0 && out != 0 }
    }

    fn set(&self, name: &str, value: CFTypeRef) -> bool {
        let name = CFString::new(name);
        unsafe { AXUIElementSetAttributeValue(self.0.as_CFTypeRef(), name.as_concrete_TypeRef(), value) == 0 }
    }

    pub fn set_text(&self, name: &str, value: &str) -> bool {
        self.set(name, CFString::new(value).as_CFTypeRef())
    }

    pub fn set_on(&self, name: &str) -> bool {
        self.set(name, CFBoolean::true_value().as_CFTypeRef())
    }

    pub fn actions(&self) -> Vec<String> {
        let mut out: CFArrayRef = null();
        if unsafe { AXUIElementCopyActionNames(self.0.as_CFTypeRef(), &mut out) } != 0 || out.is_null() {
            return vec![];
        }
        let all: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(out) };
        all.iter().map(|v| text(&v)).collect()
    }

    pub fn act(&self, name: &str) -> Result<()> {
        let action = CFString::new(name);
        match unsafe { AXUIElementPerformAction(self.0.as_CFTypeRef(), action.as_concrete_TypeRef()) } {
            // -25204: el programa tardó en contestar. Pasa cuando el botón abre un cuadro y espera ahí.
            0 | -25204 => Ok(()),
            -25202 => bail!("Ese elemento ya no está. Leé la ventana de nuevo."),
            e => bail!("El programa no aceptó la acción ({name}, {e})"),
        }
    }
}

pub fn text(v: &CFType) -> String {
    if let Some(s) = v.downcast::<CFString>() {
        return s.to_string();
    }
    if v.type_of() == CFAttributedString::type_id() {
        let s = unsafe { CFString::wrap_under_get_rule(CFAttributedStringGetString(v.as_CFTypeRef() as *const c_void as CFAttributedStringRef)) };
        return s.to_string();
    }
    if let Some(n) = v.downcast::<CFNumber>() {
        return n.to_f64().map(|n| n.to_string()).unwrap_or_default();
    }
    String::new()
}

pub fn on(v: &CFType) -> Option<bool> {
    v.downcast::<CFBoolean>().map(bool::from)
}

pub fn elements(v: &CFType) -> Vec<Element> {
    if v.type_of() != CFArray::<CFType>::type_id() {
        return vec![];
    }
    let all: CFArray<CFType> = unsafe { CFArray::wrap_under_get_rule(v.as_CFTypeRef() as CFArrayRef) };
    all.iter().map(|e| Element(e.clone())).collect()
}

pub fn texts(v: &CFType) -> Vec<String> {
    elements(v).iter().map(|e| text(&e.0)).filter(|t| !t.is_empty()).collect()
}
