//! Aperçus des fenêtres au survol du Dock : quand ouvrir le panneau, que montrer, quand le fermer.

use crate::ax;
use crate::permissions;
use crate::previews::board::Action;
use crate::previews::dock::{self, Dock, Item, contains};
use crate::previews::media::{Command, Player, Status};
use crate::previews::panel::Panel;
use crate::previews::windows::{self, Thumbnail, Window};
use crate::previews::{layout, settings};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchQueueAttr, DispatchRetained};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSEvent, NSEventMask, NSScreen, NSWorkspace};
use objc2_foundation::{NSObject, NSObjectProtocol, NSString, NSTimer};
use std::cell::{Cell, OnceCell, RefCell};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Temps d'arrêt sur une icône avant d'ouvrir, puis pour passer à une autre.
const OPEN_DELAY: Duration = Duration::from_millis(180);
const SWITCH_DELAY: Duration = Duration::from_millis(90);
/// Temps hors du panneau et de l'icône avant de fermer.
const CLOSE_DELAY: Duration = Duration::from_millis(250);
const REFRESH: Duration = Duration::from_millis(1500);
/// Le temps que l'app ferme ou réduise sa fenêtre, animation comprise.
const AFTER_ACTION: Duration = Duration::from_millis(450);
/// Le temps que le lecteur passe au morceau suivant.
const AFTER_COMMAND: Duration = Duration::from_millis(350);
/// Cadence du suivi du pointeur, seulement quand un panneau est ouvert ou attendu.
const TICK: f64 = 1.0 / 30.0;
/// Numéro de la demande en cours : les réponses à une demande dépassée sont ignorées.
static REQUEST: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// N'existe que sur le thread principal.
    static DELEGATE: OnceCell<Retained<Delegate>> = const { OnceCell::new() };
}

struct Shown {
    item: Item,
    player: Option<Player>,
    left: Option<Instant>,
    refresh_at: Instant,
}

#[derive(Default)]
pub struct State {
    running: Cell<bool>,
    dock: RefCell<Option<Dock>>,
    panel: OnceCell<Panel>,
    shown: RefCell<Option<Shown>>,
    pending: RefCell<Option<(Item, Instant)>>,
    /// App cliquée dans le Dock : son panneau ne revient pas tant qu'on n'a pas quitté l'icône.
    muted: RefCell<Option<Item>>,
    ticker: RefCell<Option<Retained<NSTimer>>>,
    monitor: RefCell<Option<Retained<AnyObject>>>,
}

define_class!(
    // SAFETY: NSObject accepte d'être héritée, et `Delegate` n'a pas de `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = State]
    pub struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    impl Delegate {
        #[unsafe(method(tick:))]
        fn on_tick(&self, _: &NSTimer) {
            self.tick();
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(State::default());
        // SAFETY: initialiseur de NSObject.
        unsafe { msg_send![super(this), init] }
    }

    fn start(&self) {
        let state = self.ivars();
        if state.running.replace(true) {
            return;
        }
        state.panel.get_or_init(|| Panel::new(self.mtm()));
        // Un clic ailleurs que dans le panneau le referme ; celui sur le Dock garde son effet habituel.
        let clicked = RcBlock::new(|_| with_app(Delegate::clicked_elsewhere));
        let mask = NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::OtherMouseDown;
        state.monitor.replace(NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &clicked));
        self.watch();
    }

    fn stop(&self) {
        let state = self.ivars();
        if !state.running.replace(false) {
            return;
        }
        if let Some(monitor) = state.monitor.take() {
            // SAFETY: rendu par `addGlobalMonitor…`, et retiré une seule fois.
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
        state.dock.replace(None);
        state.pending.replace(None);
        state.muted.replace(None);
        self.hide(true);
    }

    /// (Re)branche le suivi du Dock dès que c'est possible.
    fn watch(&self) {
        let state = self.ivars();
        if !state.running.get() {
            return;
        }
        let trusted = ax::trusted();
        let current = state.dock.borrow().as_ref().map(|d| d.pid);
        if trusted && current.is_some() && current == dock::pid() {
            return;
        }
        if !trusted {
            if current.is_some() {
                state.dock.replace(None);
                self.hide(true);
            }
            return;
        }
        state.dock.replace(Dock::watch(dock_changed));
    }

    /// L'icône survolée vient de changer.
    fn hover_changed(&self) {
        let state = self.ivars();
        let item = state.dock.borrow().as_ref().and_then(|d| d.hovered(self.mtm()));
        let Some(item) = item else {
            state.muted.replace(None);
            state.pending.replace(None);
            return;
        };
        if state.muted.borrow().as_ref().is_some_and(|m| m.path == item.path) {
            return;
        }
        state.muted.replace(None);
        if let Some(shown) = state.shown.borrow_mut().as_mut().filter(|s| s.item.path == item.path) {
            shown.item = item;
            shown.left = None;
            state.pending.replace(None);
            return;
        }
        // Le Dock répète parfois la même annonce : elle ne doit pas relancer l'attente.
        let same = state.pending.borrow().as_ref().is_some_and(|(p, _)| p.path == item.path);
        if !same {
            state.pending.replace(Some((item, Instant::now())));
            self.tick_on();
        }
    }

    fn tick_on(&self) {
        let mut ticker = self.ivars().ticker.borrow_mut();
        if ticker.is_none() {
            // SAFETY: `Delegate` implémente ce sélecteur et vit autant que l'app.
            *ticker = Some(unsafe {
                NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                    TICK,
                    self,
                    sel!(tick:),
                    None,
                    true,
                )
            });
        }
    }

    fn tick(&self) {
        let state = self.ivars();
        let pointer = NSEvent::mouseLocation();
        let now = Instant::now();

        // Le Dock n'annonce pas toujours que l'on quitte une icône : le pointeur fait foi.
        let left = state.muted.borrow().as_ref().is_some_and(|m| !contains(&m.frame, pointer));
        if left {
            state.muted.replace(None);
        }
        // Bouton enfoncé : l'utilisateur déplace quelque chose, on ne s'en mêle pas.
        if NSEvent::pressedMouseButtons() != 0 {
            state.pending.replace(None);
        }
        let delay = if state.shown.borrow().is_some() { SWITCH_DELAY } else { OPEN_DELAY };
        let due = state.pending.borrow().as_ref().is_some_and(|(_, since)| now - *since >= delay);
        if due {
            state.pending.replace(None);
            // Le Dock a pu bouger (agrandissement, apparition) : on relit la position.
            let item = state.dock.borrow().as_ref().and_then(|d| d.hovered(self.mtm()));
            if let Some(item) = item.filter(|i| contains(&i.frame, pointer)) {
                self.request(item, true);
            }
        }

        let mut close = false;
        let mut refresh = None;
        if let (Some(shown), Some(panel)) = (state.shown.borrow_mut().as_mut(), state.panel.get()) {
            let frame = panel.frame();
            let inside = [frame, shown.item.frame, layout::bridge(&shown.item.frame, &frame)]
                .iter()
                .any(|r| contains(r, pointer));
            if inside {
                shown.left = None;
            } else {
                close = now - *shown.left.get_or_insert(now) >= CLOSE_DELAY;
            }
            if now >= shown.refresh_at {
                shown.refresh_at = now + REFRESH;
                refresh = Some(shown.item.clone());
            }
        }
        if close {
            self.hide(false);
        } else if let Some(item) = refresh {
            self.request(item, false);
        }
        if state.shown.borrow().is_none()
            && state.pending.borrow().is_none()
            && state.muted.borrow().is_none()
            && let Some(ticker) = state.ticker.borrow_mut().take()
        {
            ticker.invalidate();
        }
    }

    /// Demande la liste des fenêtres, puis leurs images, hors du thread principal.
    fn request(&self, item: Item, opening: bool) {
        let request = REQUEST.fetch_add(1, Ordering::Relaxed) + 1;
        let scale = NSScreen::screens(self.mtm()).iter().map(|s| s.backingScaleFactor()).fold(1.0, f64::max);
        let pixels = settings::height() * scale;
        let capture = permissions::screen();
        requests().exec_async(move || {
            let current = move || REQUEST.load(Ordering::Relaxed) == request;
            if !current() {
                return;
            }
            let pids = windows::processes(&item.path);
            let windows = windows::list(&pids);
            let player = Player::among(&pids).map(|p| (p, p.status()));
            let ids: Vec<u32> = windows.iter().map(|w| w.id).collect();
            on_main(move |app| {
                if current() {
                    app.present(item, windows, player, opening);
                }
            });
            if capture {
                captures().exec_async(move || {
                    for id in ids {
                        if !current() {
                            return;
                        }
                        if let Some(image) = windows::thumbnail(id, pixels) {
                            on_main(move |app| app.set_image(id, &image));
                        }
                    }
                });
            }
        });
    }

    fn present(
        &self,
        item: Item,
        windows: Vec<Window>,
        player: Option<(Player, Option<Status>)>,
        opening: bool,
    ) {
        let state = self.ivars();
        let Some(panel) = state.panel.get() else { return };
        // Lecteur trop occupé pour répondre : on garde ce qu'on savait de lui.
        let player = player.and_then(|(player, status)| {
            let same = state.shown.borrow().as_ref().is_some_and(|s| s.player == Some(player));
            Some((player, status.or_else(|| panel.board.status().filter(|_| same))?))
        });
        // Une fois ouvert, le panneau reste tant qu'il a quelque chose à montrer.
        // Un lecteur de musique s'ouvre même sans fenêtre, pour ses commandes.
        let enough = match () {
            _ if player.is_some() => 0,
            _ if opening && !settings::single() => 2,
            _ => 1,
        };
        if windows.len() < enough || (!opening && state.shown.borrow().is_none()) {
            self.hide(false);
            return;
        }
        let screens = NSScreen::screens(self.mtm());
        let middle = dock::center(&item.frame);
        let screen = screens.iter().find(|s| contains(&s.frame(), middle)).or_else(|| screens.firstObject());
        let Some(screen) = screen.map(|s| s.visibleFrame()) else { return };

        let sizes: Vec<_> = windows.iter().map(|w| w.size).collect();
        let layout = layout::arrange(&sizes, player.is_some(), settings::height(), item.edge, screen.size);
        let frame = layout::place(layout.size, &item.frame, item.edge, &screen);
        let icon = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(&item.path));
        let (player, status) = player.unzip();
        panel.board.show(windows, layout, Some(icon), status);
        panel.show(frame);
        panel.board.refresh_pointed();
        state.shown.replace(Some(Shown { item, player, left: None, refresh_at: Instant::now() + REFRESH }));
        self.tick_on();
    }

    fn set_image(&self, id: u32, image: &Thumbnail) {
        if let Some(panel) = self.ivars().panel.get().filter(|_| self.ivars().shown.borrow().is_some()) {
            panel.board.set_image(id, image);
        }
    }

    fn hide(&self, at_once: bool) {
        REQUEST.fetch_add(1, Ordering::Relaxed);
        self.ivars().shown.replace(None);
        if let Some(panel) = self.ivars().panel.get() {
            panel.hide(at_once);
        }
    }

    fn clicked_elsewhere(&self) {
        let state = self.ivars();
        let item = state.dock.borrow().as_ref().and_then(|d| d.hovered(self.mtm()));
        let pointer = NSEvent::mouseLocation();
        state.muted.replace(item.filter(|i| contains(&i.frame, pointer)));
        state.pending.replace(None);
        self.hide(true);
        if state.muted.borrow().is_some() {
            self.tick_on();
        }
    }

    fn act(&self, window: Window, action: Action) {
        if action == Action::Focus {
            self.hide(true);
            requests().exec_async(move || window.focus());
            return;
        }
        if let Some(shown) = self.ivars().shown.borrow_mut().as_mut() {
            shown.refresh_at = Instant::now() + AFTER_ACTION;
        }
        requests().exec_async(move || match action {
            Action::Close => window.close(),
            _ => window.toggle_minimized(),
        });
    }

    /// S'adresse au lecteur affiché, puis relit son état.
    fn tell_player(&self, work: impl FnOnce(Player) + Send + 'static) {
        let Some(player) = self.ivars().shown.borrow().as_ref().and_then(|s| s.player) else { return };
        commands().exec_async(move || {
            work(player);
            on_main(|app| {
                if let Some(shown) = app.ivars().shown.borrow_mut().as_mut() {
                    shown.refresh_at = Instant::now() + AFTER_COMMAND;
                }
            });
        });
    }
}

/// Allume ou éteint les aperçus.
pub fn set(on: bool) {
    if !on {
        return with_app(Delegate::stop);
    }
    let mtm = MainThreadMarker::new().expect("fil principal");
    DELEGATE.with(|d| d.get_or_init(|| Delegate::new(mtm)).start());
}

/// À appeler régulièrement : le Dock redémarre parfois, et l'autorisation peut arriver plus tard.
pub fn watch() {
    with_app(Delegate::watch);
}

/// Clic sur une carte du panneau.
pub fn act(window: Window, action: Action) {
    with_app(|app| app.act(window, action));
}

/// Clic dans la barre de lecture.
pub fn play(command: Command) {
    with_app(|app| app.tell_player(move |p| p.send(command)));
}

/// Demande à macOS le droit de piloter le lecteur affiché.
pub fn allow_player() {
    with_app(|app| app.tell_player(|p| p.ask()));
}

fn dock_changed() {
    with_app(Delegate::hover_changed);
}

fn with_app(work: impl FnOnce(&Delegate)) {
    DELEGATE.with(|d| {
        if let Some(app) = d.get() {
            work(app);
        }
    });
}

fn on_main(work: impl FnOnce(&Delegate) + Send + 'static) {
    DispatchQueue::main().exec_async(move || with_app(work));
}

/// Demandes aux autres apps, l'une après l'autre, sans jamais bloquer l'interface.
fn requests() -> &'static DispatchQueue {
    static QUEUE: OnceLock<DispatchRetained<DispatchQueue>> = OnceLock::new();
    QUEUE.get_or_init(|| {
        DispatchQueue::new("com.toevenstay.passerelle.previews.requests", DispatchQueueAttr::SERIAL)
    })
}

/// Captures à part : l'une d'elles peut traîner sans retarder un clic.
fn captures() -> &'static DispatchQueue {
    static QUEUE: OnceLock<DispatchRetained<DispatchQueue>> = OnceLock::new();
    QUEUE.get_or_init(|| {
        DispatchQueue::new("com.toevenstay.passerelle.previews.captures", DispatchQueueAttr::SERIAL)
    })
}

/// Commandes de lecture à part : la première attend que l'utilisateur réponde à macOS.
fn commands() -> &'static DispatchQueue {
    static QUEUE: OnceLock<DispatchRetained<DispatchQueue>> = OnceLock::new();
    QUEUE.get_or_init(|| {
        DispatchQueue::new("com.toevenstay.passerelle.previews.commands", DispatchQueueAttr::SERIAL)
    })
}
