//! Fonctions privées du serveur graphique (SkyLight).
//!
//! macOS n'offre rien de public pour activer une fenêtre précise d'un autre bureau.
//! Ces fonctions sont cherchées à l'exécution : si l'une disparaît, seule la fonctionnalité
//! concernée est perdue.

use crate::private;
use crate::sky::SKYLIGHT;
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use std::ptr::NonNull;

type Connection = unsafe extern "C" fn() -> i32;
type SpacesOf = unsafe extern "C" fn(i32, i32, &CFArray) -> *mut CFArray;
type Displays = unsafe extern "C" fn(i32) -> *mut CFArray;
type ProcessFor = unsafe extern "C" fn(i32, *mut Process) -> i32;
type SetFront = unsafe extern "C" fn(*const Process, u32, u32) -> i32;
type PostEvent = unsafe extern "C" fn(*const Process, *const u8) -> i32;

/// Ancien identifiant de processus, encore attendu par ces fonctions.
#[repr(C)]
#[derive(Default)]
struct Process {
    high: u32,
    low: u32,
}

const ALL_SPACES: i32 = 7;
const USER_GENERATED: u32 = 0x200;

fn connection() -> Option<i32> {
    // SAFETY: sans argument.
    private!(SKYLIGHT, c"CGSMainConnectionID" as Connection).map(|f| unsafe { f() })
}

/// Prend possession d'un tableau rendu par une fonction « Copy » ou « Create ».
fn owned(array: *mut CFArray) -> Option<CFRetained<CFArray<CFType>>> {
    // SAFETY: le tableau nous appartient et ne contient que des objets CF.
    NonNull::new(array).map(|a| unsafe { CFRetained::cast_unchecked(CFRetained::from_raw(a)) })
}

/// Bureaux qui contiennent cette fenêtre.
pub fn spaces_of(window: u32) -> Vec<i64> {
    let (Some(spaces), Some(connection)) =
        (private!(SKYLIGHT, c"CGSCopySpacesForWindows" as SpacesOf), connection())
    else {
        return Vec::new();
    };
    let windows = CFArray::from_retained_objects(&[CFNumber::new_i32(window as i32)]);
    // SAFETY: tableau de nombres, comme attendu.
    let found = owned(unsafe { spaces(connection, ALL_SPACES, windows.as_opaque()) });
    found.iter().flat_map(|a| a.iter()).filter_map(|v| v.downcast::<CFNumber>().ok()?.as_i64()).collect()
}

/// Bureau actuellement affiché sur chaque écran.
pub fn current_spaces() -> Vec<i64> {
    let (Some(displays), Some(connection)) =
        (private!(SKYLIGHT, c"CGSCopyManagedDisplaySpaces" as Displays), connection())
    else {
        return Vec::new();
    };
    // SAFETY: rend un tableau de dictionnaires, un par écran.
    let displays = owned(unsafe { displays(connection) });
    let current = |display: CFRetained<CFType>| {
        let space = lookup(display.downcast::<CFDictionary>().ok()?, "Current Space")?;
        lookup(space.downcast::<CFDictionary>().ok()?, "ManagedSpaceID")?
            .downcast::<CFNumber>()
            .ok()?
            .as_i64()
    };
    displays.iter().flat_map(|a| a.iter()).filter_map(current).collect()
}

/// Valeur d'un dictionnaire dont les clés sont des chaînes.
pub fn lookup(dictionary: CFRetained<CFDictionary>, key: &str) -> Option<CFRetained<CFType>> {
    // SAFETY: les dictionnaires passés ici viennent du système, avec des clés chaînes.
    let typed = unsafe { CFRetained::cast_unchecked::<CFDictionary<CFString, CFType>>(dictionary) };
    typed.get(&CFString::from_str(key))
}

/// Met une fenêtre précise au premier plan, en changeant de bureau si besoin.
pub fn bring_to_front(pid: i32, window: u32) -> bool {
    let (Some(process_for), Some(set_front), Some(post)) = (
        private!(SKYLIGHT, c"GetProcessForPID" as ProcessFor),
        private!(SKYLIGHT, c"_SLPSSetFrontProcessWithOptions" as SetFront),
        private!(SKYLIGHT, c"SLPSPostEventRecordTo" as PostEvent),
    ) else {
        return false;
    };
    let mut process = Process::default();
    // Événement « cette fenêtre devient la fenêtre active », à l'appui puis au relâchement.
    let mut event = [0u8; 0xf8];
    event[0x04] = 0xf8;
    event[0x3a] = 0x10;
    event[0x3c..0x40].copy_from_slice(&window.to_ne_bytes());
    event[0x20..0x30].fill(0xff);
    // SAFETY: structures à la taille et au format attendus, valides pendant les appels.
    unsafe {
        if process_for(pid, &mut process) != 0 || set_front(&process, window, USER_GENERATED) != 0 {
            return false;
        }
        for phase in [0x01, 0x02] {
            event[0x08] = phase;
            post(&process, event.as_ptr());
        }
    }
    true
}
