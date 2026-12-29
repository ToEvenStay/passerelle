//! Chef d'orchestre : les boutons de la barre, le panneau, et le rythme de chaque fonction.

use crate::calendar::{self, Calendar};
use crate::center::Center;
use crate::date::Day;
use crate::icons::{Button, Icons};
use crate::lang::t;
use crate::menus::Menus;
use crate::settings::{self, Flag};
use crate::sound::{self};
use crate::ui::{self, later};
use crate::window::Settings;
use crate::{ax, icons, import, mixer, permissions, player, previews, scroll, servers, sky, wheel};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{
    NSAppearanceCustomization, NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSButton,
    NSControlStateValueOff, NSControlStateValueOn, NSEvent, NSEventMask, NSMenu, NSMenuItem, NSPopover,
    NSPopoverBehavior, NSRunningApplication, NSStatusBar, NSStatusItem, NSVariableStatusItemLength, NSView,
    NSViewController, NSWorkspace, NSWorkspaceActiveSpaceDidChangeNotification,
    NSWorkspaceDidActivateApplicationNotification,
};
use objc2_app_kit::{
    NSApplicationDidChangeScreenParametersNotification, NSApplicationWillTerminateNotification,
};
use objc2_foundation::{
    NSDistributedNotificationCenter, NSNotification, NSNotificationCenter, NSNotificationName, NSRectEdge,
    NSString, NSTimer, NSUserDefaults, ns_string,
};
use std::cell::{Cell, OnceCell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;

pub const WEBSITE: &str = "https://timonerie.toevenstay.com";
const TICK: f64 = 0.4;
/// Plus loin du bord droit que n'importe quelle icône.
const FAR_LEFT: f64 = 100_000.0;
/// Assez près pour que nos autres boutons ne passent jamais devant la flèche.
const NEAR: f64 = 300.0;

const PREFERRED: &str = "NSStatusItem Preferred Position";

/// Place d'un bouton depuis le bord droit, lue par macOS à sa création.
fn prefer(name: &str, place: f64) {
    let defaults = NSUserDefaults::standardUserDefaults();
    defaults.setDouble_forKey(place, &NSString::from_str(&format!("{PREFERRED} {name}")));
    // macOS retient aussi qu'un bouton était masqué, et le recréerait invisible.
    for kind in ["Visible", "VisibleCC"] {
        defaults.removeObjectForKey(&NSString::from_str(&format!("NSStatusItem {kind} {name}")));
    }
}

/// Une place mémorisée par macOS passe avant la nôtre : la flèche change alors de nom.
fn arrow_name() -> String {
    let count = NSUserDefaults::standardUserDefaults().integerForKey(ns_string!("arrow"));
    format!("passerelle fleche {count}")
}

pub fn rename_arrow() {
    let defaults = NSUserDefaults::standardUserDefaults();
    defaults.removeObjectForKey(&NSString::from_str(&format!("{PREFERRED} {}", arrow_name())));
    let key = ns_string!("arrow");
    defaults.setInteger_forKey(defaults.integerForKey(key) + 1, key);
}

/// Nos propres boutons, parmi les icônes à ranger.
pub const OWN_ICON: &str = "passerelle:icon";
pub const OWN_CALENDAR: &str = "passerelle:calendar";
pub const OWN_SOUND: &str = "passerelle:sound";
pub const OWN_SERVERS: &str = "passerelle:servers";

/// Les apps d'où viennent ces fonctions. Ouvertes, elles gardent la main, sinon tout serait
/// affiché deux fois.
const ELDERS: [(Flag, &str, &str); 3] = [
    (Flag::Previews, "Lucarne", "com.toevenstay.lucarne"),
    (Flag::Player, "Ponton", "com.toevenstay.ponton"),
    (Flag::Servers, "Vigie", "com.toevenstay.vigie"),
];

#[derive(Clone, Copy, PartialEq)]
enum Shown {
    Nothing,
    Mixer,
    Calendar,
}

pub struct App {
    pub mtm: MainThreadMarker,
    pub menus: Menus,
    pub icons: Icons,
    pub calendar: Calendar,
    center: Center,
    /// Où le calendrier s'est ouvert en dernier.
    anchor: RefCell<Option<Retained<NSView>>>,
    /// Vue sous laquelle le panneau est affiché.
    placed: RefCell<Option<Retained<NSView>>>,
    pub window: Settings,
    popover: Retained<NSPopover>,
    shown: Cell<Shown>,
    /// Apps affichées dans le panneau du son, pour ne le refaire que s'il change.
    listed: RefCell<Vec<(String, bool)>>,
    date: RefCell<Option<(Retained<NSStatusItem>, Day)>>,
    /// Bouton du volume des apps, et icône de Timonerie.
    mixer: RefCell<Option<Retained<NSStatusItem>>>,
    icon: RefCell<Option<Retained<NSStatusItem>>>,
    /// Bouton des serveurs de développement.
    servers: RefCell<Option<Retained<NSStatusItem>>>,
    /// Lesquelles des `ELDERS` sont ouvertes.
    elders: Cell<[bool; 3]>,
    /// Scroll Reverser est ouvert.
    conflict: Cell<bool>,
    /// Accessibilité et écran, tels que vus la dernière fois.
    granted: Cell<(bool, bool)>,
    beats: Cell<u64>,
}

thread_local! {
    static APP: OnceCell<Rc<App>> = const { OnceCell::new() };
}

/// Accès à l'app depuis une action. Sans effet avant le lancement.
pub fn with(work: impl FnOnce(&App)) {
    if let Some(app) = APP.with(|app| app.get().cloned()) {
        work(&app);
    }
}

pub fn blocked() -> bool {
    let mut blocked = false;
    with(|app| blocked = app.icons.blocked());
    blocked
}

pub fn conflict() -> bool {
    let mut conflict = false;
    with(|app| conflict = app.conflict.get());
    conflict
}

/// Essai demandé en compilation de débogage : `TIMONERIE_ESSAI=son`, par exemple.
pub fn trial(name: &str) -> bool {
    cfg!(debug_assertions) && std::env::var("TIMONERIE_ESSAI").is_ok_and(|v| v == name)
}

fn scroll_reverser() -> bool {
    if trial("defilement") {
        return false;
    }
    is_open("com.pilotmoon.scroll-reverser")
}

fn is_open(id: &str) -> bool {
    !NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(id)).is_empty()
}

fn elders() -> [bool; 3] {
    ELDERS.map(|(_, _, id)| is_open(id))
}

/// Nom de l'app d'origine, si elle est ouverte et garde donc cette fonction.
pub fn elder(flag: Flag) -> Option<&'static str> {
    let mut found = None;
    with(|app| {
        let open = app.elders.get();
        found = ELDERS.iter().zip(open).find(|((f, ..), open)| *f == flag && *open).map(|((_, n, _), _)| *n);
    });
    found
}

/// Ouvre les réglages à cet onglet.
pub fn open_settings(tab: isize) {
    with(|app| {
        app.window.show(app.mtm);
        app.window.select(tab);
    });
}

define_class!(
    // SAFETY: NSObject accepte d'être héritée, et `Delegate` n'a pas de `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        /// Sans icône dans le Dock, relancer l'app est le geste naturel pour voir sa fenêtre.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_reopen(&self, _: &NSApplication, _: bool) -> bool {
            if Flag::Servers.get() && servers::dock::enabled() && elder(Flag::Servers).is_none() {
                servers::app::show_window();
            } else {
                with(|app| app.window.show(app.mtm));
            }
            false
        }
    }
);

/// La session vient de s'ouvrir : le Dock, lancé avec elle, a moins d'une minute.
fn session_starting() -> bool {
    let dock = NSRunningApplication::runningApplicationsWithBundleIdentifier(ns_string!("com.apple.dock"));
    let Some(dock) = dock.firstObject() else { return true };
    age(dock.processIdentifier()).is_some_and(|seconds| seconds < 60)
}

/// Âge d'un processus, en secondes. `launchDate` reste vide pour ceux du système.
fn age(pid: libc::pid_t) -> Option<u64> {
    // SAFETY: structure de nombres, que zéro remplit valablement ; sa taille est transmise.
    let (info, read, size) = unsafe {
        let mut info: libc::proc_bsdinfo = std::mem::zeroed();
        let size = size_of_val(&info) as i32;
        let target = (&raw mut info).cast();
        let read = libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, target, size);
        (info, read, size)
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    (read == size).then(|| now.saturating_sub(info.pbi_start_tvsec))
}

/// L'app a changé de nom sans changer d'identifiant : l'ancienne, ou une copie, s'efface.
fn replace_others() {
    let own = std::process::id() as i32;
    let id = ns_string!("com.toevenstay.passerelle");
    for other in NSRunningApplication::runningApplicationsWithBundleIdentifier(id) {
        if other.processIdentifier() != own {
            other.terminate();
        }
    }
}

pub fn run() {
    replace_others();
    import::once();
    let mtm = MainThreadMarker::new().expect("fil principal");
    let application = NSApplication::sharedApplication(mtm);
    application.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    // SAFETY: `init` de NSObject, sans variable à initialiser.
    let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(mtm), init] };
    application.setMainMenu(Some(&servers::app::edit_menu(mtm)));
    application.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    let popover = NSPopover::new(mtm);
    popover.setBehavior(NSPopoverBehavior::ApplicationDefined);
    popover.setAnimates(false);
    let app = Rc::new(App {
        mtm,
        menus: Menus::default(),
        icons: Icons::default(),
        calendar: Calendar::default(),
        center: Center::default(),
        anchor: RefCell::default(),
        placed: RefCell::default(),
        window: Settings::default(),
        popover,
        shown: Cell::new(Shown::Nothing),
        listed: RefCell::default(),
        date: RefCell::default(),
        mixer: RefCell::default(),
        icon: RefCell::default(),
        servers: RefCell::default(),
        elders: Cell::new(elders()),
        conflict: Cell::new(scroll_reverser()),
        granted: Cell::new((permissions::accessibility(), permissions::screen())),
        beats: Cell::default(),
    });
    APP.with(|cell| cell.set(app).ok());
    // La barre des menus n'est prête qu'une fois la boucle lancée.
    later(0.0, || with(App::start));
    application.run();
}

fn listen(center: &NSNotificationCenter, name: &NSNotificationName, work: impl Fn() + 'static) {
    let block = RcBlock::new(move |_: NonNull<NSNotification>| work());
    // SAFETY: le bloc est copié ; l'observateur reste en place toute la vie de l'app.
    unsafe {
        std::mem::forget(center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block));
    }
}

impl App {
    fn start(&self) {
        ax::limit_waiting();
        self.settings_changed();
        if Flag::Sound.get() {
            sound::start(settings::volumes());
        }
        self.observe();
        let beat = RcBlock::new(|_: NonNull<NSTimer>| with(App::tick));
        // SAFETY: le bloc reste sur le fil principal, comme la minuterie.
        let timer = unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(TICK, true, &beat) };
        timer.setTolerance(TICK / 4.0);
        // Sans fenêtre, on croirait que rien ne s'est ouvert. À l'ouverture de session, on reste discret.
        let granted = permissions::accessibility();
        if !granted || !session_starting() {
            self.window.show(self.mtm);
            // Sans autorisation, rien ne marche, autant l'expliquer.
            if !granted {
                self.window.select(2);
            }
        }
        if trial("son") {
            later(1.0, || with(App::show_mixer));
        } else if trial("calendrier") {
            later(1.0, || with(App::show_calendar));
        }
        if trial("menu") {
            later(1.0, || with(App::show_menu));
        }
        if trial("choix") {
            later(3.0, || with(|app| app.window.try_choices()));
        }
        for tab in 0..9 {
            if trial(&tab.to_string()) {
                later(1.0, move || {
                    with(|app| {
                        app.window.show(app.mtm);
                        app.window.select(tab);
                    });
                });
            }
        }
    }

    fn observe(&self) {
        let moved = NSEventMask::MouseMoved | NSEventMask::LeftMouseDragged;
        let clicked = NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown;
        let on_move = || {
            with(|app| {
                app.icons.pointer(app.mtm);
                if Flag::HideMenus.get() {
                    app.menus.pointer(app.mtm);
                }
            });
        };
        let global = RcBlock::new(move |_: NonNull<NSEvent>| on_move());
        let local = RcBlock::new(move |event: NonNull<NSEvent>| {
            on_move();
            event.as_ptr()
        });
        let click = RcBlock::new(|_: NonNull<NSEvent>| {
            with(|app| {
                app.close_popover();
                app.icons.click(app.mtm);
            });
        });
        // SAFETY: les blocs sont copiés et rendent l'événement reçu ; surveillance permanente.
        unsafe {
            std::mem::forget(NSEvent::addGlobalMonitorForEventsMatchingMask_handler(moved, &global));
            std::mem::forget(NSEvent::addLocalMonitorForEventsMatchingMask_handler(moved, &local));
            std::mem::forget(NSEvent::addGlobalMonitorForEventsMatchingMask_handler(clicked, &click));
        }

        let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
        let refresh = || {
            with(|app| {
                if Flag::HideMenus.get() {
                    app.menus.update(app.mtm);
                }
            });
        };
        let repaint = move || {
            with(|app| app.menus.repaint());
            player::app::follow();
            refresh();
        };
        // SAFETY: constantes exportées par AppKit.
        unsafe {
            listen(&workspace, NSWorkspaceDidActivateApplicationNotification, refresh);
            listen(&workspace, NSWorkspaceActiveSpaceDidChangeNotification, repaint);
            let own = NSNotificationCenter::defaultCenter();
            listen(&own, NSApplicationDidChangeScreenParametersNotification, repaint);
            listen(&own, NSApplicationWillTerminateNotification, sound::stop);
        }
        let system = NSDistributedNotificationCenter::defaultCenter();
        for name in ["com.apple.desktop", "AppleInterfaceThemeChangedNotification"] {
            // Le nouveau fond met un instant à s'afficher.
            listen(&system, &NSString::from_str(name), move || later(1.5, repaint));
        }
    }

    /// La flèche doit rester à gauche de toutes les icônes, dépliées ou non.
    pub fn check_arrow(&self) {
        let mut own: Vec<_> = self.icon.borrow().iter().cloned().collect();
        own.extend(self.mixer.borrow().iter().cloned());
        own.extend(self.servers.borrow().iter().cloned());
        own.extend(self.date.borrow().iter().map(|(item, _)| item.clone()));
        self.icons.watch_arrow(&own, self.mtm);
    }

    fn tick(&self) {
        let beat = self.beats.get();
        self.beats.set(beat.wrapping_add(1));
        self.icons.tick(self.mtm);
        wheel::locate(self.mtm);
        if Flag::HideMenus.get() || Flag::Center.get() {
            self.menus.update(self.mtm);
        }
        self.show_center();
        if beat.is_multiple_of(5) {
            self.icons.apply();
            self.check_arrow();
            let conflict = scroll_reverser();
            if self.conflict.replace(conflict) != conflict {
                self.apply_scrolling();
            }
            let elders = elders();
            if self.elders.replace(elders) != elders {
                self.show_items();
                self.window.refresh(self.mtm);
            }
            previews::app::watch();
            let granted = (permissions::accessibility(), permissions::screen());
            if self.granted.replace(granted) != granted {
                self.window.refresh(self.mtm);
            }
            if !scroll::running() && granted.0 {
                scroll::start();
            }
            if self.date.borrow().as_ref().is_some_and(|(_, day)| *day != Day::today()) {
                self.show_date();
            }
        }
        if self.shown.get() == Shown::Mixer && beat.is_multiple_of(3) {
            sound::refresh();
            if *self.listed.borrow() != listing() {
                self.show_mixer();
            }
        }
    }

    /// Une fonction héritée d'une autre app est-elle à nous ?
    fn ours(&self, flag: Flag) -> bool {
        flag.get() && elder(flag).is_none()
    }

    /// Un réglage a changé : on réapplique tout.
    pub fn settings_changed(&self) {
        self.apply_scrolling();
        self.show_date();
        self.show_buttons();
        self.show_center();
        wheel::set(Flag::Wheel.get());
        self.icons.apply();
        if Flag::HideMenus.get() {
            self.menus.update(self.mtm);
        } else {
            self.menus.remove();
        }
        if Flag::Sound.get() { sound::start(settings::volumes()) } else { sound::stop() }
    }

    fn apply_scrolling(&self) {
        if self.conflict.get() {
            scroll::set(scroll::Rule::default(), scroll::Rule::default());
        } else {
            scroll::set(settings::mouse(), settings::pad());
        }
    }

    fn show_center(&self) {
        if !Flag::Center.get() {
            return self.center.remove();
        }
        // Un bouton de la barre sait si elle est claire ou sombre.
        let mut items: Vec<_> = self.icon.borrow().iter().cloned().collect();
        items.extend(self.mixer.borrow().iter().cloned());
        items.extend(self.servers.borrow().iter().cloned());
        items.extend(self.date.borrow().iter().map(|(item, _)| item.clone()));
        items.extend(self.icons.buttons.borrow().iter().map(|b| b.item.clone()));
        let button = items
            .iter()
            .filter_map(|i| i.button(self.mtm))
            .find(|b| b.window().is_some_and(|w| w.isVisible()));
        self.center.update(self, button.map(|b| b.effectiveAppearance()));
    }

    /// Le bouton du volume et l'icône de Timonerie, selon les réglages.
    /// Repliés, nos boutons attendent leur groupe comme ceux des autres apps. On les recrée
    /// à chaque fois : macOS oublie la place d'un bouton seulement masqué.
    fn show_items(&self) {
        previews::app::set(self.ours(Flag::Previews));
        player::app::set(self.ours(Flag::Player));
        servers::app::set(self.ours(Flag::Servers));
        let sync = |slot: &RefCell<Option<Retained<NSStatusItem>>>, on: bool, name: &str, act: fn(&App)| {
            let mut slot = slot.borrow_mut();
            if !on {
                if let Some(item) = slot.take() {
                    NSStatusBar::systemStatusBar().removeStatusItem(&item);
                }
                return None;
            }
            let item = slot.get_or_insert_with(|| {
                prefer(name, NEAR);
                let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
                item.setAutosaveName(Some(&NSString::from_str(name)));
                if let Some(button) = item.button(self.mtm) {
                    let base: &NSButton = &button;
                    ui::on(base, move |_: &NSButton| with(act));
                }
                item
            });
            item.button(self.mtm)
        };
        if let Some(button) = sync(
            &self.icon,
            Flag::Icon.get() && self.icons.shows(OWN_ICON),
            "passerelle icone",
            App::show_menu,
        ) {
            button.setImage(Some(&ui::emblem()));
            button.setToolTip(Some(ns_string!("Timonerie")));
        }
        let sound = Flag::Sound.get() && Flag::SoundButton.get() && self.icons.shows(OWN_SOUND);
        if !Flag::Sound.get() && self.shown.get() == Shown::Mixer {
            self.close_popover();
        }
        if let Some(button) = sync(&self.mixer, sound, "passerelle son", App::toggle_mixer) {
            let hint = t("Volume des apps", "App volume");
            button.setImage(ui::image("slider.horizontal.3", hint).as_deref());
            button.setToolTip(Some(&NSString::from_str(hint)));
        }
        let had = self.servers.borrow().is_some();
        let on = self.ours(Flag::Servers) && self.icons.shows(OWN_SERVERS);
        // Son clic ouvre un panneau ou un menu : les serveurs le gèrent eux-mêmes.
        let button = sync(&self.servers, on, "passerelle serveurs", |_| {});
        if had != on {
            servers::app::adopt(button);
        }
        self.show_date();
    }

    /// Menu de l'icône : les réglages, et les fonctions à portée de clic.
    fn show_menu(&self) {
        self.close_popover();
        let Some(item) = self.icon.borrow().clone() else { return };
        let menu = NSMenu::new(self.mtm);
        let open = ui::menu_item(t("Réglages…", "Settings…"), self.mtm, || {
            with(|app| app.window.show(app.mtm));
        });
        menu.addItem(&open);
        if Flag::Sound.get() {
            menu.addItem(&ui::menu_item(t("Volume des apps…", "App volume…"), self.mtm, || {
                later(0.0, || with(App::show_mixer));
            }));
        }
        if self.ours(Flag::Servers) {
            menu.addItem(&ui::menu_item(
                t("Serveurs de développement…", "Dev servers…"),
                self.mtm,
                || {
                    later(0.0, servers::app::show);
                },
            ));
        }
        menu.addItem(&NSMenuItem::separatorItem(self.mtm));
        for (name, flag) in [
            (t("Replier des icônes", "Fold icons"), Flag::Tidy),
            (t("Masquer les menus des apps", "Hide app menus"), Flag::HideMenus),
            (t("Calendrier", "Calendar"), Flag::Calendar),
            (t("Date et heure au centre", "Centered date and time"), Flag::Center),
            (t("Volume de chaque app", "Volume of each app"), Flag::Sound),
            (t("Volume du Mac à la molette", "Mac volume with the wheel"), Flag::Wheel),
            (t("Inverser la molette de la souris", "Reverse the mouse wheel"), Flag::MouseVertical),
            (t("Aperçu des fenêtres du Dock", "Dock window previews"), Flag::Previews),
            (t("Spotify à côté du Dock", "Spotify beside the Dock"), Flag::Player),
            (t("Serveurs de développement", "Dev servers"), Flag::Servers),
        ] {
            let line = ui::menu_item(name, self.mtm, move || {
                flag.set(!flag.get());
                with(|app| {
                    app.settings_changed();
                    app.window.fill(app.mtm);
                });
            });
            line.setState(if flag.get() { NSControlStateValueOn } else { NSControlStateValueOff });
            menu.addItem(&line);
        }
        menu.addItem(&NSMenuItem::separatorItem(self.mtm));
        menu.addItem(&ui::menu_item(t("Quitter Timonerie", "Quit Timonerie"), self.mtm, || with(App::quit)));
        // Le menu n'est posé que le temps du clic, pour être toujours à jour.
        item.setMenu(Some(&menu));
        if let Some(button) = item.button(self.mtm) {
            // SAFETY: sans expéditeur.
            unsafe { button.performClick(None) };
        }
        item.setMenu(None);
    }

    /// Un bouton par groupe, et la flèche s'il y a des icônes repliées.
    pub fn show_buttons(&self) {
        let places = settings::active_places();
        let mut wanted = Vec::new();
        if places.values().any(|p| p.is_empty()) && !self.icons.blocked() {
            wanted.push((String::new(), String::new()));
        }
        for group in settings::groups() {
            if places.values().any(|p| *p == group.name) {
                wanted.push((group.name, group.symbol));
            }
        }
        let bar = NSStatusBar::systemStatusBar();
        let mut buttons = self.icons.buttons.borrow_mut();
        buttons.retain(|b| {
            let kept = wanted.iter().any(|(name, _)| *name == b.group);
            if !kept {
                bar.removeStatusItem(&b.item);
            }
            kept
        });
        for (name, symbol) in wanted {
            if !buttons.iter().any(|b| b.group == name) {
                buttons.push(Button { item: self.new_button(&name), group: name.clone() });
            }
            let Some(button) = buttons.iter().find(|b| b.group == name) else { continue };
            let Some(view) = button.item.button(self.mtm) else { continue };
            let folded = t("Icônes repliées", "Folded icons");
            let (symbol, hint) = match (name.is_empty(), self.icons.is_open(&name)) {
                (false, _) => (symbol.as_str(), name.as_str()),
                (true, false) => ("chevron.left", folded),
                (true, true) => ("chevron.right", folded),
            };
            view.setImage(ui::image(symbol, hint).as_deref());
            view.setToolTip(Some(&NSString::from_str(hint)));
        }
        drop(buttons);
        self.show_items();
    }

    fn new_button(&self, group: &str) -> Retained<NSStatusItem> {
        // macOS se souvient, sous ce nom, de l'endroit où l'utilisateur l'a glissé.
        let name = if group.is_empty() { arrow_name() } else { format!("passerelle {group}") };
        prefer(&name, if group.is_empty() { FAR_LEFT } else { NEAR });
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        item.setAutosaveName(Some(&NSString::from_str(&name)));
        if let Some(button) = item.button(self.mtm) {
            let base: &NSButton = &button;
            let group = group.to_string();
            ui::on(base, move |_: &NSButton| with(|app| app.icons.reveal(&group)));
        }
        item
    }

    fn show_date(&self) {
        let mut date = self.date.borrow_mut();
        if !Flag::Calendar.get() || !self.icons.shows(OWN_CALENDAR) {
            if let Some((item, _)) = date.take() {
                NSStatusBar::systemStatusBar().removeStatusItem(&item);
            }
            return;
        }
        let today = Day::today();
        let (item, shown) = date.get_or_insert_with(|| {
            prefer("passerelle calendrier", NEAR);
            let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
            item.setAutosaveName(Some(ns_string!("passerelle calendrier")));
            if let Some(button) = item.button(self.mtm) {
                let base: &NSButton = &button;
                ui::on(base, |b: &NSButton| with(|app| app.toggle_calendar(b)));
            }
            (item, today)
        });
        *shown = today;
        if let Some(button) = item.button(self.mtm) {
            button.setImage(Some(&calendar::icon(today)));
            button.setToolTip(Some(&NSString::from_str(t("Calendrier", "Calendar"))));
        }
    }

    fn toggle_mixer(&self) {
        if self.shown.get() == Shown::Mixer { self.close_popover() } else { self.show_mixer() }
    }

    /// Ouvre le mois sous la vue cliquée, ou le ferme.
    pub fn toggle_calendar(&self, from: &NSView) {
        let same = self.anchor.replace(Some(from.retain())).is_some_and(|old| *old == *from);
        if self.shown.get() == Shown::Calendar && same {
            self.close_popover();
        } else {
            self.calendar.reset();
            self.show_calendar();
        }
    }

    fn show_mixer(&self) {
        sound::refresh();
        self.listed.replace(listing());
        // Son bouton est masqué ou replié : le panneau s'ouvre sous l'icône de Timonerie.
        let items = [self.mixer.borrow().clone(), self.icon.borrow().clone()];
        let item = items.into_iter().flatten().next();
        if let Some(button) = item.and_then(|i| i.button(self.mtm)) {
            self.present(Shown::Mixer, &mixer::view(self.mtm), &button);
        }
    }

    pub fn show_calendar(&self) {
        let anchor = self.anchor.borrow().clone();
        if let Some(from) = anchor.filter(|a| a.window().is_some()) {
            self.present(Shown::Calendar, &self.calendar.view(self.mtm), &from);
        }
    }

    fn present(&self, shown: Shown, view: &NSView, from: &NSView) {
        let size = view.fittingSize();
        let controller = NSViewController::new(self.mtm);
        controller.setView(view);
        self.popover.setContentViewController(Some(&controller));
        self.popover.setContentSize(size);
        let moved = self.popover.isShown()
            && self.shown.get() == Shown::Calendar
            && shown == Shown::Calendar
            && self.placed.replace(Some(from.retain())).is_none_or(|old| *old != *from);
        if self.shown.replace(shown) != shown || moved || !self.popover.isShown() {
            self.placed.replace(Some(from.retain()));
            self.popover.close();
            self.popover.showRelativeToRect_ofView_preferredEdge(from.bounds(), from, NSRectEdge::MinY);
            // Sans cela, macOS dessine les boutons comme ceux d'une fenêtre en retrait.
            if let Some(window) = view.window() {
                window.makeKeyWindow();
            }
        }
    }

    pub fn close_popover(&self) {
        if self.shown.replace(Shown::Nothing) != Shown::Nothing {
            self.popover.close();
        }
    }

    pub fn quit(&self) {
        NSApplication::sharedApplication(self.mtm).terminate(None::<&AnyObject>);
    }
}

fn listing() -> Vec<(String, bool)> {
    mixer::shown().into_iter().map(|a| (a.id, a.playing)).collect()
}

/// Décrit ce que voit Timonerie, pour comprendre une icône ou un menu manquant.
pub fn describe() {
    println!("accessibilité {}, écran {}", permissions::accessibility(), permissions::screen());
    println!("son {:?}, dossier Applications {}", sky::audio_grant(), icons::installed());
    for found in icons::inventory(&icons::candidates()) {
        println!("icône : {} ({})", found.name, found.id);
    }
    sound::start(Default::default());
    sound::wait();
    for app in sound::list() {
        println!("son : {} ({}){}", app.name, app.id, if app.playing { ", joue" } else { "" });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_the_age_of_a_process() {
        assert!(super::age(std::process::id() as i32).is_some_and(|seconds| seconds < 60));
    }
}
