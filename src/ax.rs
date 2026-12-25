//! Accès sûr à l'API d'accessibilité de macOS : lire et piloter les éléments des autres apps.

use objc2_application_services::{AXError, AXIsProcessTrusted, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{CFArray, CFRetained, CFString, CFType, CGPoint, CGSize};
use std::ffi::c_void;
use std::ptr::{NonNull, null};

/// Une app figée ne doit pas nous figer : au-delà, l'appel échoue.
const TIMEOUT: f32 = 0.4;

#[derive(Clone)]
pub struct Element(CFRetained<AXUIElement>);

// SAFETY: un AXUIElement est une référence immuable vers un objet distant ;
// ses fonctions s'appellent depuis n'importe quel thread.
unsafe impl Send for Element {}
unsafe impl Sync for Element {}

pub fn trusted() -> bool {
    // SAFETY: simple lecture d'état.
    unsafe { AXIsProcessTrusted() }
}

/// Applique le délai maximal à tous les appels de ce processus.
pub fn limit_waiting() {
    // SAFETY: l'élément « système » porte le réglage global.
    unsafe { AXUIElement::new_system_wide().set_messaging_timeout(TIMEOUT) };
}

impl Element {
    /// Élément affiché à cet endroit, quelle que soit l'app.
    pub fn at(point: CGPoint) -> Option<Self> {
        let mut found: *const AXUIElement = null();
        // SAFETY: en cas de succès, l'élément rendu nous appartient.
        unsafe {
            let whole = AXUIElement::new_system_wide();
            let error =
                whole.copy_element_at_position(point.x as f32, point.y as f32, NonNull::from(&mut found));
            if error != AXError::Success {
                return None;
            }
            NonNull::new(found.cast_mut()).map(|e| Self(CFRetained::from_raw(e)))
        }
    }

    pub fn app(pid: i32) -> Self {
        // SAFETY: un pid inexistant donne un élément dont les appels échouent.
        Self(unsafe { AXUIElement::new_application(pid) })
    }

    fn get(&self, name: &str) -> Option<CFRetained<CFType>> {
        let mut value: *const CFType = null();
        // SAFETY: en cas de succès, la valeur rendue nous appartient.
        unsafe {
            let error = self.0.copy_attribute_value(&CFString::from_str(name), NonNull::from(&mut value));
            if error != AXError::Success {
                return None;
            }
            NonNull::new(value.cast_mut()).map(|v| CFRetained::from_raw(v))
        }
    }

    pub fn element(&self, name: &str) -> Option<Element> {
        self.get(name)?.downcast::<AXUIElement>().ok().map(Element)
    }

    pub fn elements(&self, name: &str) -> Vec<Element> {
        let Some(array) = self.get(name).and_then(|v| v.downcast::<CFArray>().ok()) else {
            return Vec::new();
        };
        // SAFETY: tout tableau contient des objets CF ; on vérifie ensuite leur type.
        let array = unsafe { CFRetained::cast_unchecked::<CFArray<CFType>>(array) };
        array.iter().filter_map(|v| v.downcast::<AXUIElement>().ok().map(Element)).collect()
    }

    pub fn text(&self, name: &str) -> Option<String> {
        self.get(name)?.downcast::<CFString>().ok().map(|s| s.to_string())
    }

    /// Position et taille, avec l'origine en haut à gauche de l'écran principal.
    pub fn frame(&self) -> Option<(CGPoint, CGSize)> {
        let (mut point, mut size) = (CGPoint::ZERO, CGSize::ZERO);
        self.value("AXPosition", AXValueType::CGPoint, NonNull::from(&mut point).cast())?;
        self.value("AXSize", AXValueType::CGSize, NonNull::from(&mut size).cast())?;
        Some((point, size))
    }

    fn value(&self, name: &str, kind: AXValueType, out: NonNull<c_void>) -> Option<()> {
        let value = self.get(name)?.downcast::<AXValue>().ok()?;
        // SAFETY: `frame` passe un pointeur du type annoncé par `kind`.
        unsafe { value.value(kind, out) }.then_some(())
    }

    pub fn perform(&self, action: &str) -> bool {
        // SAFETY: une action inconnue rend simplement une erreur.
        unsafe { self.0.perform_action(&CFString::from_str(action)) == AXError::Success }
    }
}
