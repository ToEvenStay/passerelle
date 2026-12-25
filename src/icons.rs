//! Range les icônes de la barre des menus et les déplie au survol d'un bouton.
//!
//! Depuis macOS 27, la barre est une seule fenêtre : on ne peut plus déplacer les icônes
//! des autres. On demande donc à macOS de n'afficher que certaines apps, par le mécanisme
//! de son mode examen. macOS remet tout en place dès que Passerelle se ferme.
//! L'idée vient de Hidden Bar (licence MIT, Console Labs).

use crate::ax::Element;
use crate::settings::{self, Flag};
use crate::sky;
use crate::ui::later;
use block2::RcBlock;
use dispatch2::{DispatchQoS, DispatchQueue, GlobalQueueIdentifier};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, NSObject};
use objc2::{MainThreadMarker, msg_send};
use objc2_app_kit::{NSEvent, NSRunningApplication, NSScreen, NSStatusBar, NSStatusItem, NSWorkspace};
use objc2_core_foundation::CGPoint;
use objc2_foundation::{NSArray, NSBundle, NSError, NSNumber, NSString};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::time::{Duration, Instant};

/// Icônes de macOS que l'on sait ranger, avec leur numéro dans ce mécanisme.
pub const SYSTEM: [(i32, &str, &str, &str); 5] = [
    (6, "Wi-Fi", "Wi-Fi", "wifi"),
    (1, "Bluetooth", "Bluetooth", "wave.3.right"),
    (5, "Son", "Sound", "speaker.wave.2"),
    (3, "Recopie de l'écran", "Screen Mirroring", "display"),
    (8, "Centre de contrôle", "Control Center", "switch.2"),
];
/// L'heure de macOS, dans ce même mécanisme.
const CLOCK: i32 = 2;
const SYSTEM_PREFIX: &str = "macos:";
const LAST_SYSTEM: i32 = 63;

/// Le pointeur qui ne fait que passer ne déplie rien.
const HOVER: f64 = 0.12;
/// Les icônes glissent en se dépliant : on laisse finir le mouvement.
const SETTLE: Duration = Duration::from_millis(700);
const LEAVE: Duration = Duration::from_millis(600);
/// À gauche du bouton, on reste dans la zone des icônes.
const REACH: f64 = 260.0;
/// Distances à gauche de la flèche où une autre icône se verrait.
const PROBES: [f64; 4] = [10.0, 20.0, 30.0, 45.0];

pub fn system_id(number: i32) -> String {
    format!("{SYSTEM_PREFIX}{number}")
}

/// Ce que macOS doit garder visible.
#[derive(Clone, PartialEq, Debug, Default)]
struct Allowed {
    system: Vec<i32>,
    apps: Vec<String>,
}

/// `None` : rien à masquer, on laisse la barre tranquille.
fn allowed(
    running: &BTreeSet<String>,
    places: &BTreeMap<String, String>,
    open: Option<&str>,
    clock: bool,
) -> Option<Allowed> {
    let hidden = |id: &str| places.get(id).is_some_and(|group| Some(group.as_str()) != open);
    let system: Vec<i32> =
        (0..=LAST_SYSTEM).filter(|n| !hidden(&system_id(*n)) && (clock || *n != CLOCK)).collect();
    let apps: Vec<String> = running.iter().filter(|id| !hidden(id)).cloned().collect();
    let whole = system.len() as i32 == LAST_SYSTEM + 1 && apps.len() == running.len();
    (!whole).then_some(Allowed { system, apps })
}

/// Demande en cours auprès de macOS. La barre redevient normale quand elle disparaît.
struct Hold(Retained<NSObject>);

impl Drop for Hold {
    fn drop(&mut self) {
        // SAFETY: méthode vérifiée par `available`.
        unsafe {
            let _: () = msg_send![&self.0, invalidate];
        }
    }
}

fn classes() -> Option<(&'static AnyClass, &'static AnyClass)> {
    let framework = c"/System/Library/PrivateFrameworks/MenuBarClientCore.framework/MenuBarClientCore";
    sky::symbol(framework, c"objc_msgSend")?;
    let configuration = AnyClass::get(c"MBAssessmentModeConfiguration")?;
    let assertion = AnyClass::get(c"MBAssessmentModeAssertion")?;
    let known = configuration
        .instance_method(objc2::sel!(initWithAllowedSystemItems:allowedBundleIdentifiers:))
        .is_some()
        && assertion.instance_method(objc2::sel!(activateWithConfiguration:completionHandler:)).is_some()
        && assertion.instance_method(objc2::sel!(invalidate)).is_some();
    known.then_some((configuration, assertion))
}

fn hold(wanted: &Allowed) -> Option<Hold> {
    let (configuration, assertion) = classes()?;
    let system: Vec<_> = wanted.system.iter().map(|n| NSNumber::new_i32(*n)).collect();
    let apps: Vec<_> = wanted.apps.iter().map(|a| NSString::from_str(a)).collect();
    let answer = RcBlock::new(|error: *mut NSError| {
        if !error.is_null() {
            DispatchQueue::main().exec_async(|| {
                crate::app::with(|app| app.icons.refused());
            });
        }
    });
    // SAFETY: classes et méthodes vérifiées par `classes`, avec les arguments qu'elles attendent.
    unsafe {
        let blank: Allocated<NSObject> = msg_send![configuration, alloc];
        let configuration: Option<Retained<NSObject>> = msg_send![
            blank,
            initWithAllowedSystemItems: &*NSArray::from_retained_slice(&system),
            allowedBundleIdentifiers: &*NSArray::from_retained_slice(&apps)
        ];
        let assertion: Option<Retained<NSObject>> = msg_send![assertion, new];
        let hold = Hold(assertion?);
        let _: () =
            msg_send![&hold.0, activateWithConfiguration: &*configuration?, completionHandler: &*answer];
        Some(hold)
    }
}

/// macOS n'affiche que les apps du dossier Applications quand le mécanisme est actif :
/// lancée d'ailleurs, Passerelle ferait disparaître son propre bouton.
pub fn installed() -> bool {
    in_applications(&NSBundle::mainBundle().bundlePath().to_string())
}

pub fn in_applications(path: &str) -> bool {
    path.starts_with("/Applications/") || path.starts_with("/System/")
}

/// Bouton qui déplie un groupe.
pub struct Button {
    pub group: String,
    pub item: Retained<NSStatusItem>,
}

#[derive(Default)]
pub struct Icons {
    pub buttons: RefCell<Vec<Button>>,
    held: RefCell<Option<(Allowed, Hold)>>,
    /// Groupe déplié.
    open: RefCell<Option<String>>,
    hovered: RefCell<Option<String>>,
    opened_at: Cell<Option<Instant>>,
    left_at: Cell<Option<Instant>>,
    /// Fenêtres déjà là au moment de déplier : elles ne retiennent pas les icônes.
    before: RefCell<HashSet<u32>>,
    /// macOS a refusé : inutile d'insister avant le prochain lancement.
    blocked: Cell<bool>,
    /// Le temps d'ouvrir le centre de notifications, que ce mécanisme bloque.
    clock_since: Cell<Option<Instant>>,
    /// Dernière remise à gauche de la flèche, et combien de suite.
    moved: Cell<Option<(Instant, u32)>>,
    /// Rien n'est replié pendant qu'elle change de place.
    moving: Cell<bool>,
    /// Vue derrière une icône dépliée : à corriger une fois la barre repliée.
    late: Cell<bool>,
}

/// Icône trouvée dans la barre.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub id: String,
    pub name: String,
    pub path: String,
}

fn running() -> BTreeSet<String> {
    let apps = NSWorkspace::sharedWorkspace().runningApplications();
    apps.iter().filter_map(|a| a.bundleIdentifier()).map(|id| id.to_string()).collect()
}

impl Icons {
    pub fn blocked(&self) -> bool {
        self.blocked.get()
    }

    pub fn is_open(&self, group: &str) -> bool {
        self.open.borrow().as_deref() == Some(group)
    }

    fn refused(&self) {
        self.blocked.set(true);
        self.held.borrow_mut().take();
        crate::app::with(|app| app.show_buttons());
    }

    /// Un bouton de Passerelle se range comme les autres, mais c'est elle qui le masque.
    pub fn shows(&self, own: &str) -> bool {
        self.blocked.get() || settings::active_places().get(own).is_none_or(|group| self.is_open(group))
    }

    /// Accorde la barre aux réglages, aux apps ouvertes et au groupe déplié.
    pub fn apply(&self) {
        if self.blocked.get() || self.moving.get() || self.clock_since.get().is_some() || !installed() {
            self.held.borrow_mut().take();
            return;
        }
        let wanted = allowed(
            &running(),
            &settings::active_places(),
            self.open.borrow().as_deref(),
            !Flag::Center.get(),
        );
        if self.held.borrow().as_ref().map(|(a, _)| a) == wanted.as_ref() {
            return;
        }
        let next = wanted.and_then(|w| hold(&w).map(|h| (w, h)));
        // L'ancienne demande ne tombe qu'une fois la nouvelle posée : rien ne clignote.
        let old = self.held.replace(next);
        later(0.05, move || drop(old));
    }

    /// La flèche est la dernière des icônes, tout à gauche. Une app qui vient de s'ouvrir
    /// peut passer devant : on regarde s'il y a une icône plus à gauche.
    pub fn watch_arrow(&self, own: &[Retained<NSStatusItem>], mtm: MainThreadMarker) {
        if self.moving.get() || self.clock_since.get().is_some() {
            return;
        }
        let Some(height) = NSScreen::screens(mtm).firstObject().map(|s| s.frame().size.height) else {
            return;
        };
        let buttons = self.buttons.borrow();
        let arrow = buttons.iter().find(|b| b.group.is_empty()).and_then(|b| b.item.button(mtm)?.window());
        let Some(frame) = arrow.map(|w| w.frame()).filter(|f| f.origin.x != 0.0) else { return };
        // L'accessibilité ne répond pas pour nos propres boutons : on lit leur place.
        let place = |item: &Retained<NSStatusItem>| {
            let window = item.button(mtm)?.window().filter(|w| w.isVisible())?;
            let at = window.frame().origin;
            // Seulement sur le même écran, donc à la même hauteur.
            ((at.y - frame.origin.y).abs() < 1.0 && at.x != 0.0).then_some(at.x)
        };
        let groups = buttons.iter().filter(|b| !b.group.is_empty()).map(|b| &b.item);
        let ahead = own.iter().chain(groups).filter_map(place).any(|x| x < frame.origin.x);
        drop(buttons);
        if ahead || (self.late.get() && self.open.borrow().is_none()) {
            self.move_arrow();
            return;
        }
        let middle = height - frame.origin.y - frame.size.height / 2.0;
        let queue = GlobalQueueIdentifier::QualityOfService(DispatchQoS::Utility);
        DispatchQueue::global_queue(queue).exec_async(move || {
            let ahead = PROBES.iter().any(|away| {
                let found = Element::at(CGPoint::new(frame.origin.x - away, middle));
                found.and_then(|e| e.text("AXSubrole")).as_deref() == Some("AXMenuExtra")
            });
            DispatchQueue::main().exec_async(move || {
                crate::app::with(
                    |app| if ahead { app.icons.move_arrow() } else { app.icons.moved.set(None) },
                );
            });
        });
    }

    fn move_arrow(&self) {
        let tries = self.moved.get().map_or(0, |(_, tries)| tries);
        // Si macOS n'en tient pas compte, inutile de faire clignoter la flèche.
        let wait = Duration::from_secs(if tries < 3 { 3 } else { 600 });
        if self.moving.get() {
            return;
        }
        if self.open.borrow().is_some() {
            self.late.set(true);
            return;
        }
        if self.moved.get().is_some_and(|(at, _)| at.elapsed() < wait) {
            return;
        }
        self.moved.set(Some((Instant::now(), tries + 1)));
        // macOS ne la place après toutes les icônes que si aucune n'est masquée à cet instant.
        self.moving.set(true);
        self.late.set(false);
        self.apply();
        later(0.4, || crate::app::with(|app| app.icons.renew_arrow()));
        later(1.0, || {
            crate::app::with(|app| {
                app.icons.moving.set(false);
                app.icons.apply();
            });
        });
    }

    fn renew_arrow(&self) {
        self.buttons.borrow_mut().retain(|b| {
            if b.group.is_empty() {
                NSStatusBar::systemStatusBar().removeStatusItem(&b.item);
            }
            !b.group.is_empty()
        });
        crate::app::rename_arrow();
        crate::app::with(|app| app.show_buttons());
    }

    fn unfold(&self, group: &str) {
        self.open.replace(Some(group.to_string()));
        self.opened_at.set(Some(Instant::now()));
        self.left_at.set(None);
        self.before.replace(sky::windows().iter().map(|w| w.id).collect());
        self.apply();
        crate::app::with(|app| app.show_buttons());
        // Le temps que les icônes prennent leur place.
        later(0.6, || crate::app::with(|app| app.check_arrow()));
    }

    /// Au clic, sans attendre le survol.
    pub fn reveal(&self, group: &str) {
        if !self.is_open(group) {
            self.unfold(group);
        }
    }

    pub fn fold(&self) {
        if self.open.take().is_some() {
            self.apply();
            crate::app::with(|app| app.show_buttons());
        }
    }

    /// Groupe dont le bouton est sous le pointeur, ou `Err` si le pointeur est ailleurs.
    fn under(&self, pointer: CGPoint, mtm: MainThreadMarker) -> Place {
        let Some((right, top)) = screen_corner(pointer, mtm) else { return Place::Away };
        let mut place = Place::Away;
        for button in self.buttons.borrow().iter() {
            let Some(window) = button.item.button(mtm).and_then(|b| b.window()) else { continue };
            let Some(screen) = window.screen() else { continue };
            let (frame, screen) = (window.frame(), screen.frame());
            if top > frame.size.height + 1.0 {
                return Place::Away;
            }
            // La barre est la même sur chaque écran, comptée depuis le bord droit.
            let end = screen.origin.x + screen.size.width - frame.origin.x;
            let start = end - frame.size.width;
            if (start..end).contains(&right) {
                return Place::On(button.group.clone());
            }
            if right < end + REACH {
                place = Place::Bar;
            }
        }
        place
    }

    /// Le pointeur a bougé.
    pub fn pointer(&self, mtm: MainThreadMarker) {
        let place = self.under(NSEvent::mouseLocation(), mtm);
        let Place::On(group) = place else {
            self.hovered.take();
            return;
        };
        if self.hovered.borrow().as_ref() == Some(&group) {
            return;
        }
        self.hovered.replace(Some(group.clone()));
        let settled = self.opened_at.get().is_none_or(|at| at.elapsed() > SETTLE);
        if !settled || self.is_open(&group) || !settings::active_places().values().any(|g| *g == group) {
            return;
        }
        later(HOVER, move || {
            crate::app::with(|app| {
                if app.icons.hovered.borrow().as_ref() == Some(&group) && !app.icons.is_open(&group) {
                    app.icons.unfold(&group);
                }
            });
        });
    }

    /// À intervalles réguliers : replier quand on s'en va, suivre les apps qui s'ouvrent.
    pub fn tick(&self, mtm: MainThreadMarker) {
        if let Some(since) = self.clock_since.get() {
            if since.elapsed() > Duration::from_millis(1500) && !notification_center_open() {
                self.clock_since.set(None);
                self.apply();
            }
            return;
        }
        if self.open.borrow().is_none() {
            return;
        }
        let away = matches!(self.under(NSEvent::mouseLocation(), mtm), Place::Away);
        if !away || self.panel_open(mtm) {
            self.left_at.set(None);
            return;
        }
        let left = self.left_at.get().unwrap_or_else(Instant::now);
        self.left_at.set(Some(left));
        if left.elapsed() > LEAVE {
            self.fold();
        }
    }

    /// Un menu ou une fenêtre ouverte depuis une icône est encore à l'écran.
    fn panel_open(&self, mtm: MainThreadMarker) -> bool {
        let tallest = NSScreen::screens(mtm).iter().map(|s| s.frame().size.height).fold(0.0, f64::max);
        let before = self.before.borrow();
        sky::windows().iter().any(|w| {
            w.layer > 0
                && w.alpha > 0.0
                && !before.contains(&w.id)
                && !matches!(w.owner.as_str(), "Window Server" | "Dock")
                && w.frame.size.height > 40.0
                && w.frame.size.height < tallest * 0.95
        })
    }

    /// macOS ignore les clics sur l'heure tant que des icônes sont masquées. On remet la
    /// barre entière, on ouvre le centre de notifications, puis on range à nouveau.
    pub fn click(&self, mtm: MainThreadMarker) {
        // L'heure de macOS est retirée quand la nôtre est au centre : rien à cliquer.
        if Flag::Center.get() || self.held.borrow().is_none() || self.clock_since.get().is_some() {
            return;
        }
        let Some((right, top)) = screen_corner(NSEvent::mouseLocation(), mtm) else { return };
        if top > 40.0 || right > 160.0 {
            return;
        }
        let Some((start, width)) = clock().map(|(_, start, width)| (start, width)) else { return };
        let Some(screen) = NSScreen::mainScreen(mtm).map(|s| s.frame()) else { return };
        let edge = screen.origin.x + screen.size.width;
        if right > edge - start || right < edge - start - width {
            return;
        }
        self.notifications();
    }

    /// Ouvre le centre de notifications, par l'heure de macOS.
    pub fn notifications(&self) {
        self.clock_since.set(Some(Instant::now()));
        self.held.borrow_mut().take();
        later(0.3, || press_clock(12));
    }
}

enum Place {
    On(String),
    Bar,
    Away,
}

/// Distance du pointeur au coin supérieur droit de son écran.
fn screen_corner(pointer: CGPoint, mtm: MainThreadMarker) -> Option<(f64, f64)> {
    NSScreen::screens(mtm).iter().map(|s| s.frame()).find_map(|f| {
        let (right, top) = (f.origin.x + f.size.width, f.origin.y + f.size.height);
        // Tout en haut, le pointeur touche le bord : on l'inclut.
        let inside =
            pointer.x >= f.origin.x && pointer.x < right && pointer.y >= f.origin.y && pointer.y <= top;
        inside.then_some((right - pointer.x, top - pointer.y))
    })
}

pub fn pid_of(id: &str) -> Option<i32> {
    let apps = NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(id));
    apps.firstObject().map(|a| a.processIdentifier())
}

/// L'heure de macOS, avec sa position et sa largeur.
fn clock() -> Option<(Element, f64, f64)> {
    let bar = Element::app(pid_of("com.apple.MenuBarAgent")?).element("AXExtrasMenuBar")?;
    let clock = bar.elements("AXChildren").iter().find_map(|holder| {
        let mut items = holder.elements("AXChildren").into_iter();
        items.find(|i| i.text("AXIdentifier").as_deref() == Some("com.apple.menuextra.clock"))
    })?;
    let (place, size) = clock.frame()?;
    Some((clock, place.x, size.width))
}

/// L'heure met un instant à revenir dans la barre : on insiste un peu.
fn press_clock(tries: u32) {
    let pressed = clock().is_some_and(|(clock, ..)| clock.perform("AXPress"));
    if !pressed && tries > 0 {
        later(0.1, move || press_clock(tries - 1));
    }
}

fn notification_center_open() -> bool {
    let Some(pid) = pid_of("com.apple.notificationcenterui") else { return false };
    sky::windows().iter().any(|w| w.pid == pid && w.alpha > 0.0 && w.frame.size.height > 300.0)
}

/// Apps qui ont une icône dans la barre. Lent : chaque app est interrogée, à appeler hors
/// du fil principal. Les icônes masquées à ce moment-là n'y figurent pas toutes.
pub fn inventory(apps: &[(i32, String, String, String)]) -> Vec<Found> {
    let own = std::process::id() as i32;
    let shown = |pid: i32| {
        Element::app(pid).element("AXExtrasMenuBar").is_some_and(|bar| !bar.elements("AXChildren").is_empty())
    };
    apps.iter()
        .filter(|(pid, id, ..)| *pid != own && id != "com.apple.MenuBarAgent" && shown(*pid))
        .map(|(_, id, name, path)| Found { id: id.clone(), name: name.clone(), path: path.clone() })
        .collect()
}

/// Siri est la seule icône que ce service affiche encore, et son nom ne dirait rien à personne.
fn display_name(id: &str, name: String) -> String {
    if id == "com.apple.systemuiserver" { "Siri".to_string() } else { name }
}

/// Apps ouvertes : processus, identifiant, nom et emplacement.
pub fn candidates() -> Vec<(i32, String, String, String)> {
    let apps = NSWorkspace::sharedWorkspace().runningApplications();
    apps.iter()
        .filter_map(|a| {
            let id = a.bundleIdentifier()?.to_string();
            let path = a.bundleURL()?.path()?.to_string();
            let name = display_name(&id, a.localizedName()?.to_string());
            Some((a.processIdentifier(), id, name, path))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    fn places(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
        entries.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn leaves_the_bar_alone_when_nothing_is_put_away() {
        assert_eq!(allowed(&set(&["a", "b"]), &places(&[]), None, true), None);
        assert_eq!(allowed(&set(&["a"]), &places(&[("absente", "")]), None, true), None);
    }

    #[test]
    fn hides_what_is_put_away() {
        let found = allowed(&set(&["a", "b", "c"]), &places(&[("b", ""), ("c", "Travail")]), None, true);
        assert_eq!(found.map(|f| f.apps), Some(vec!["a".to_string()]));
    }

    #[test]
    fn unfolds_one_group_at_a_time() {
        let places = places(&[("b", ""), ("c", "Travail")]);
        let found = allowed(&set(&["a", "b", "c"]), &places, Some("Travail"), true);
        assert_eq!(found.map(|f| f.apps), Some(vec!["a".to_string(), "c".to_string()]));
    }

    #[test]
    fn hides_system_icons_too() {
        let found = allowed(&set(&["a"]), &places(&[("macos:6", "")]), None, true).expect("à masquer");
        assert!(!found.system.contains(&6) && found.system.contains(&2));
        assert_eq!(allowed(&set(&["a"]), &places(&[("macos:6", "")]), Some(""), true), None);
    }

    #[test]
    fn gives_way_to_the_centered_clock() {
        let found = allowed(&set(&["a"]), &places(&[]), None, false).expect("à masquer");
        assert!(!found.system.contains(&CLOCK));
    }

    #[test]
    fn knows_where_macos_looks() {
        assert!(in_applications("/Applications/Vigie.app"));
        assert!(!in_applications("/Users/x/Applications/Vigie.app"));
    }
}
