//! Fenêtre des réglages, un onglet par fonction.

use crate::date::Day;
use crate::icons::{self, Found};
use crate::lang::t;
use crate::settings::{self, Flag, Group};
use crate::ui::{self, fix_height, fix_width, label, note, stack};
use crate::{app, calendar, login, mixer, permissions, sky};
use dispatch2::{DispatchQoS, DispatchQueue, GlobalQueueIdentifier};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSApplication, NSImageView, NSPopUpButton, NSScrollView,
    NSScrollerStyle, NSStackView, NSTabViewControllerTabStyle, NSTabViewItem, NSTextField, NSView,
    NSViewController, NSWindow, NSWindowStyleMask, NSWindowToolbarStyle, NSWorkspace,
};
use objc2_foundation::NSString;
use std::cell::{OnceCell, RefCell};

const WIDTH: f64 = 560.0;
/// Hauteur de départ : la fenêtre prend ensuite celle de l'onglet ouvert.
const HEIGHT: f64 = 440.0;
const MARGIN: f64 = 20.0;
const TEXT: f64 = WIDTH - 2.0 * MARGIN;
/// Au-delà, la liste des icônes défile.
const LIST: f64 = 296.0;

#[derive(Default)]
pub struct Settings {
    window: OnceCell<Retained<NSWindow>>,
    tabs: OnceCell<Retained<tabs::Tabs>>,
    found: RefCell<Vec<Found>>,
}

fn tab_names() -> [(&'static str, &'static str); 6] {
    [
        (t("Général", "General"), "gearshape"),
        (t("Icônes", "Icons"), "menubar.rectangle"),
        (t("Menus", "Menus"), "filemenu.and.selection"),
        (t("Défilement", "Scrolling"), "computermouse"),
        (t("Son", "Sound"), "slider.horizontal.3"),
        (t("Calendrier", "Calendar"), "calendar"),
    ]
}

/// Onglets qui préviennent quand on en change, pour ajuster la fenêtre.
mod tabs {
    use crate::app;
    use objc2::rc::Retained;
    use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
    use objc2_app_kit::{NSTabView, NSTabViewController, NSTabViewDelegate, NSTabViewItem};
    use objc2_foundation::NSObjectProtocol;

    define_class!(
        // SAFETY: la méthode redéfinie appelle celle d'origine, et `Tabs` n'a pas de `Drop`.
        #[unsafe(super(NSTabViewController))]
        #[thread_kind = MainThreadOnly]
        pub struct Tabs;

        unsafe impl NSObjectProtocol for Tabs {}

        unsafe impl NSTabViewDelegate for Tabs {
            #[unsafe(method(tabView:didSelectTabViewItem:))]
            fn selected(&self, view: &NSTabView, item: Option<&NSTabViewItem>) {
                // SAFETY: mêmes arguments que ceux reçus.
                let _: () = unsafe { msg_send![super(self), tabView: view, didSelectTabViewItem: item] };
                app::with(|app| app.window.fit());
            }
        }
    );

    impl Tabs {
        pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
            // SAFETY: initialiseur sans argument, hérité.
            unsafe { msg_send![Self::alloc(mtm), init] }
        }
    }
}

struct Page {
    lines: Vec<Retained<NSView>>,
    rows: Vec<Retained<NSView>>,
    mtm: MainThreadMarker,
}

impl Page {
    fn new(mtm: MainThreadMarker) -> Self {
        Self { lines: Vec::new(), rows: Vec::new(), mtm }
    }

    /// Ferme le groupe de lignes en cours.
    fn close(&mut self) {
        if !self.rows.is_empty() {
            let rows = std::mem::take(&mut self.rows);
            self.lines.push(ui::section(&rows, TEXT, self.mtm));
        }
    }

    fn add(&mut self, view: &NSView) {
        self.close();
        self.lines.push(view.retain());
    }

    fn title(&mut self, text: &str) {
        self.add(&label(text, 13.0, true, self.mtm));
    }

    fn note(&mut self, text: &str) {
        self.add(&note(text, TEXT, self.mtm));
    }

    fn row(&mut self, title: &str, detail: Option<&str>, controls: &[&NSView]) {
        self.rows.push(ui::row(None, title, detail, controls, TEXT, self.mtm));
    }

    fn switch(&mut self, title: &str, detail: Option<&str>, on: bool, act: impl Fn(bool) + 'static) {
        let switch = ui::switch(title, on, self.mtm, act);
        self.row(title, detail, &[&switch]);
    }

    fn flag(&mut self, title: &str, detail: Option<&str>, flag: Flag) {
        self.switch(title, detail, flag.get(), move |on| {
            flag.set(on);
            app::with(|app| app.settings_changed());
            refill();
        });
    }

    /// Rappel d'une autorisation manquante, avec le bouton pour l'accorder.
    fn missing(&mut self, granted: bool, why: &str, ask: fn()) {
        if granted {
            return;
        }
        let mark = NSImageView::new(self.mtm);
        mark.setImage(ui::image("exclamationmark.triangle.fill", "").as_deref());
        mark.setContentTintColor(Some(&objc2_app_kit::NSColor::systemOrangeColor()));
        let button = ui::button(t("Autoriser…", "Allow…"), self.mtm, ask);
        let title = t("Autorisation à donner", "Permission needed");
        self.rows.push(ui::row(Some(&mark), title, Some(why), &[&button], TEXT, self.mtm));
    }

    fn finish(mut self) -> Retained<NSStackView> {
        self.close();
        let views: Vec<&NSView> = self.lines.iter().map(|l| &**l).collect();
        let whole = stack(true, 10.0, &views, self.mtm);
        ui::pad(&whole, MARGIN);
        whole
    }
}

/// Le même réglage figure parfois dans deux onglets : on les accorde, une fois
/// l'interrupteur arrivé au bout de sa course.
fn refill() {
    ui::later(0.3, || app::with(|app| app.window.fill(app.mtm)));
}

impl Settings {
    pub fn show(&self, mtm: MainThreadMarker) {
        let window = self.window.get_or_init(|| {
            // Les onglets habituels des réglages de macOS, dans la barre d'outils.
            let tabs = tabs::Tabs::new(mtm);
            tabs.setTabStyle(NSTabViewControllerTabStyle::Toolbar);
            tabs.setCanPropagateSelectedChildViewControllerTitle(false);
            for (name, symbol) in tab_names() {
                let page = NSViewController::new(mtm);
                let area = ui::rect(0.0, 0.0, WIDTH, HEIGHT);
                page.setView(&NSView::initWithFrame(NSView::alloc(mtm), area));
                let item = NSTabViewItem::tabViewItemWithViewController(&page);
                item.setLabel(&NSString::from_str(name));
                item.setImage(ui::image(symbol, name).as_deref());
                tabs.addTabViewItem(&item);
            }
            let window = NSWindow::windowWithContentViewController(&tabs);
            window.setStyleMask(NSWindowStyleMask::Titled | NSWindowStyleMask::Closable);
            window.setToolbarStyle(NSWindowToolbarStyle::Preference);
            // SAFETY: `Settings` garde la fenêtre en vie.
            unsafe { window.setReleasedWhenClosed(false) };
            window.setTitle(&NSString::from_str("Passerelle"));
            window.setContentSize(ui::rect(0.0, 0.0, WIDTH, HEIGHT).size);
            window.center();
            self.tabs.set(tabs).ok();
            window
        });
        crate::sound::refresh();
        self.fill(mtm);
        self.search();
        if cfg!(debug_assertions) {
            // Un essai ne doit pas prendre l'écran à qui travaille.
            window.orderBack(None);
            return;
        }
        window.makeKeyAndOrderFront(None);
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    }

    /// Une autorisation a changé : on la montre sans attendre.
    pub fn refresh(&self, mtm: MainThreadMarker) {
        if self.window.get().is_some_and(|window| window.isVisible()) {
            self.fill(mtm);
            self.search();
        }
    }

    /// Choisit un onglet, par son rang.
    pub fn select(&self, index: isize) {
        if let Some(tabs) = self.tabs.get() {
            tabs.setSelectedTabViewItemIndex(index);
        }
    }

    /// Refait le contenu des onglets, sans toucher à celui qui est ouvert.
    pub fn fill(&self, mtm: MainThreadMarker) {
        let Some(tabs) = self.tabs.get() else { return };
        let pages = [general(mtm), self.icons(mtm), menus(mtm), scrolling(mtm), sound(mtm), agenda(mtm)];
        for (item, page) in tabs.tabViewItems().iter().zip(pages) {
            let Some(area) = item.viewController(mtm).map(|c| c.view()) else { continue };
            for old in area.subviews().iter() {
                old.removeFromSuperview();
            }
            page.setTranslatesAutoresizingMaskIntoConstraints(false);
            area.addSubview(&page);
            page.topAnchor().constraintEqualToAnchor(&area.topAnchor()).setActive(true);
            page.leadingAnchor().constraintEqualToAnchor(&area.leadingAnchor()).setActive(true);
        }
        self.fit();
    }

    /// Donne à la fenêtre la hauteur de l'onglet ouvert, sans bouger sa barre de titre.
    pub fn fit(&self) {
        let (Some(window), Some(tabs), Some(mtm)) =
            (self.window.get(), self.tabs.get(), MainThreadMarker::new())
        else {
            return;
        };
        let items = tabs.tabViewItems();
        let Some(item) = items.iter().nth(tabs.selectedTabViewItemIndex().max(0) as usize) else { return };
        let Some(page) = item.viewController(mtm).and_then(|c| c.view().subviews().firstObject()) else {
            return;
        };
        let old = window.frame();
        let mut new = window.frameRectForContentRect(ui::rect(0.0, 0.0, WIDTH, page.fittingSize().height));
        new.origin.x = old.origin.x;
        new.origin.y = old.origin.y + old.size.height - new.size.height;
        window.setFrame_display_animate(new, true, window.isVisible());
    }

    /// Essai : fait chaque choix de chaque menu, comme un clic, et dit ce qui est grisé.
    pub fn try_choices(&self) {
        fn visit(view: &NSView) {
            for child in view.subviews().iter() {
                visit(&child);
            }
            let Some(popup) = view.downcast_ref::<NSPopUpButton>() else { return };
            let Some(menu) = popup.menu() else { return };
            menu.update();
            let grey = popup.itemArray().iter().filter(|i| !i.isEnabled()).count();
            for index in (0..popup.numberOfItems()).rev() {
                menu.performActionForItemAtIndex(index);
                let kept = popup.indexOfSelectedItem() == index;
                println!("choix {index} : pris {kept}, {grey} grisés, rangées {}", settings::places().len());
            }
        }
        for item in self.tabs.get().iter().flat_map(|tabs| tabs.tabViewItems()) {
            println!("onglet {}", item.label());
            if let Some(page) = MainThreadMarker::new().and_then(|mtm| item.viewController(mtm)) {
                visit(&page.view());
            }
        }
    }

    /// Cherche les apps qui ont une icône, sans bloquer la fenêtre.
    fn search(&self) {
        let candidates = icons::candidates();
        let queue =
            DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(DispatchQoS::UserInitiated));
        queue.exec_async(move || {
            let found = icons::inventory(&candidates);
            DispatchQueue::main().exec_async(move || {
                app::with(|app| {
                    // Une icône masquée n'est pas toujours annoncée : on garde celles déjà vues.
                    let mut known = app.window.found.borrow_mut();
                    let before = known.len();
                    for one in found {
                        if !known.iter().any(|k| k.id == one.id) {
                            known.push(one);
                        }
                    }
                    for (_, id, name, path) in &candidates {
                        if settings::places().contains_key(id) && !known.iter().any(|k| k.id == *id) {
                            known.push(Found { id: id.clone(), name: name.clone(), path: path.clone() });
                        }
                    }
                    // Refaire la page fermerait un menu ouvert : seulement s'il y a du nouveau.
                    if known.len() != before {
                        known.sort_by_key(|k| k.name.to_lowercase());
                        drop(known);
                        app.window.fill(app.mtm);
                    }
                });
            });
        });
    }

    fn icons(&self, mtm: MainThreadMarker) -> Retained<NSStackView> {
        let mut page = Page::new(mtm);
        if !sky::is_golden_gate() {
            page.note(t("Ranger les icônes demande macOS 27.", "Tidying icons needs macOS 27."));
            return page.finish();
        }
        if app::blocked() {
            page.note(t(
                "Cette version de macOS empêche les apps de ranger les icônes de la barre. Elles restent toutes visibles.",
                "This version of macOS keeps apps from tidying menu bar icons. They all stay visible.",
            ));
        } else if !icons::installed() {
            page.note(t(
                "Pour ranger les icônes, placez Passerelle dans le dossier Applications.",
                "To tidy icons, move Passerelle to the Applications folder.",
            ));
        }
        page.flag(
            t("Replier des icônes", "Fold icons"),
            Some(t(
                "Une icône favorite reste visible. Les autres se déplient quand vous survolez la flèche, ou le bouton de leur groupe.",
                "A favorite icon stays visible. The others unfold when you point at the arrow, or at their group's button.",
            )),
            Flag::Tidy,
        );
        page.missing(
            permissions::accessibility(),
            t(
                "L'accessibilité permet de trouver les icônes.",
                "Accessibility lets Passerelle find the icons.",
            ),
            permissions::request_accessibility,
        );
        page.close();
        if !Flag::Tidy.get() {
            return page.finish();
        }

        let groups = settings::groups();
        page.title(t("Boutons de Passerelle", "Passerelle's buttons"));
        for (id, name, picture, flag) in [
            (
                app::OWN_CALENDAR,
                t("Calendrier", "Calendar"),
                Some(calendar::icon(Day::today())),
                Flag::Calendar,
            ),
            (
                app::OWN_SOUND,
                t("Volume des apps", "App volume"),
                ui::image("slider.horizontal.3", ""),
                Flag::SoundButton,
            ),
            (app::OWN_ICON, t("Icône de Passerelle", "Passerelle icon"), Some(ui::emblem()), Flag::Icon),
        ] {
            // Une fonction arrêtée n'a pas de bouton à ranger.
            if flag == Flag::SoundButton && !Flag::Sound.get() {
                continue;
            }
            let view = NSImageView::new(mtm);
            view.setImage(picture.as_deref());
            page.rows.push(place(id, name, &view, &groups, true, Some(flag), mtm));
        }
        page.title(t("Autres icônes", "Other icons"));
        let mut rows: Vec<Retained<NSView>> = Vec::new();
        for app in self.found.borrow().iter() {
            // Le service qui affiche Siri a une icône vide.
            let siri = if app.id == "com.apple.systemuiserver" { ui::image("siri", "") } else { None };
            let picture = siri.unwrap_or_else(|| {
                NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(&app.path))
            });
            let picture = NSImageView::imageViewWithImage(&picture, mtm);
            rows.push(place(
                &app.id,
                &app.name,
                &picture,
                &groups,
                icons::in_applications(&app.path),
                None,
                mtm,
            ));
        }
        for (number, fr, en, symbol) in icons::SYSTEM {
            let picture = NSImageView::new(mtm);
            picture.setImage(ui::image(symbol, "").as_deref());
            rows.push(place(&icons::system_id(number), t(fr, en), &picture, &groups, true, None, mtm));
        }
        let list = ui::section(&rows, TEXT, mtm);
        let height = list.fittingSize().height;
        if height > LIST {
            page.add(&scrolled(&list, LIST, mtm));
        } else {
            page.add(&list);
        }

        page.title(t("Groupes", "Groups"));
        for (index, group) in groups.iter().enumerate() {
            page.rows.push(group_row(index, group, mtm));
        }
        let add = ui::button(t("Nouveau groupe…", "New group…"), mtm, new_group);
        page.row(
            t("Réunir des icônes", "Gather icons"),
            Some(t(
                "Chaque groupe a son bouton dans la barre des menus.",
                "Each group gets its own menu bar button.",
            )),
            &[&add],
        );
        page.finish()
    }
}

/// Liste défilante, qui commence en haut.
fn scrolled(list: &NSView, height: f64, mtm: MainThreadMarker) -> Retained<NSScrollView> {
    let scroll = NSScrollView::new(mtm);
    scroll.setHasVerticalScroller(true);
    scroll.setScrollerStyle(NSScrollerStyle::Overlay);
    scroll.setDrawsBackground(false);
    list.setTranslatesAutoresizingMaskIntoConstraints(false);
    scroll.setDocumentView(Some(list));
    let clip = scroll.contentView();
    list.leadingAnchor().constraintEqualToAnchor(&clip.leadingAnchor()).setActive(true);
    fix_width(&scroll, TEXT);
    fix_height(&scroll, height);
    let top = list.fittingSize().height - height;
    if top > 0.0 && !list.isFlipped() {
        list.layoutSubtreeIfNeeded();
        clip.scrollToPoint(objc2_core_foundation::CGPoint::new(0.0, top));
        scroll.reflectScrolledClipView(&clip);
    }
    scroll
}

/// Une icône et sa place. `own` : l'un de nos boutons, qu'on peut aussi masquer tout à fait.
fn place(
    id: &str,
    name: &str,
    picture: &NSImageView,
    groups: &[Group],
    keepable: bool,
    own: Option<Flag>,
    mtm: MainThreadMarker,
) -> Retained<NSView> {
    fix_width(picture, 20.0);
    fix_height(picture, 20.0);
    let popup = NSPopUpButton::new(mtm);
    popup.addItemWithTitle(&NSString::from_str(t("★ Favori", "★ Favorite")));
    popup.addItemWithTitle(&NSString::from_str(t("Repliée, au survol", "Folded, on hover")));
    for group in groups {
        // Titre provisoire : `addItemWithTitle` fusionnerait un groupe nommé comme un choix fixe.
        popup.addItemWithTitle(&NSString::from_str(&format!("groupe {}", group.name)));
        if let Some(item) = popup.lastItem() {
            item.setTitle(&NSString::from_str(&group.name));
        }
    }
    let current = settings::places().get(id).cloned();
    let last = groups.len() + 2;
    if own.is_some() {
        popup.addItemWithTitle(&NSString::from_str("masquée"));
        if let Some(item) = popup.lastItem() {
            item.setTitle(&NSString::from_str(t("Toujours masquée", "Always hidden")));
        }
    }
    let index = match &current {
        _ if own.is_some_and(|flag| !flag.get()) => last,
        None => 0,
        Some(group) => groups.iter().position(|g| g.name == *group).map_or(1, |i| i + 2),
    };
    popup.selectItemAtIndex(index as isize);
    let names: Vec<String> = groups.iter().map(|g| g.name.clone()).collect();
    let key = id.to_string();
    ui::on(&*popup, move |p: &NSPopUpButton| {
        if let Some(flag) = own {
            let hidden = p.indexOfSelectedItem() as usize == last;
            flag.set(!hidden);
            refill();
            if hidden {
                return app::with(|app| app.settings_changed());
            }
        }
        let place = match p.indexOfSelectedItem() {
            ..=0 => None,
            1 => Some(""),
            index => names.get(index as usize - 2).map(String::as_str),
        };
        settings::set_place(&key, place);
        app::with(|app| app.settings_changed());
    });
    fix_width(&popup, 180.0);
    let warning = NSImageView::new(mtm);
    let mut controls: Vec<&NSView> = Vec::new();
    if !keepable {
        warning.setImage(ui::image("exclamationmark.triangle", "").as_deref());
        warning.setToolTip(Some(&NSString::from_str(t(
            "Cette app n'est pas dans le dossier Applications : macOS masque son icône dès qu'une autre est repliée.",
            "This app is not in the Applications folder: macOS hides its icon whenever another one is folded.",
        ))));
        controls.push(&warning);
    }
    controls.push(&popup);
    ui::row(Some(picture), name, None, &controls, TEXT, mtm)
}

fn group_row(index: usize, group: &Group, mtm: MainThreadMarker) -> Retained<NSView> {
    let popup = NSPopUpButton::new(mtm);
    for symbol in settings::SYMBOLS {
        popup.addItemWithTitle(&NSString::from_str(symbol));
        if let Some(item) = popup.lastItem() {
            item.setTitle(&NSString::from_str(""));
            item.setImage(ui::image(symbol, symbol).as_deref());
        }
    }
    let current = settings::SYMBOLS.iter().position(|s| *s == group.symbol).unwrap_or(0);
    popup.selectItemAtIndex(current as isize);
    ui::on(&*popup, move |p: &NSPopUpButton| {
        let mut groups = settings::groups();
        let symbol = settings::SYMBOLS.get(p.indexOfSelectedItem().max(0) as usize);
        if let (Some(group), Some(symbol)) = (groups.get_mut(index), symbol) {
            group.symbol = symbol.to_string();
            settings::set_groups(&groups);
        }
        app::with(|app| app.settings_changed());
    });
    let removed = group.name.clone();
    let remove = ui::symbol_button("trash", t("Supprimer ce groupe", "Remove this group"), mtm, move || {
        settings::remove_group(&removed);
        app::with(|app| {
            app.settings_changed();
            app.window.fill(app.mtm);
        });
    });
    ui::row(None, &group.name, None, &[&popup, &remove], TEXT, mtm)
}

fn new_group() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(t("Nom du groupe", "Group name")));
    alert.setInformativeText(&NSString::from_str(t(
        "Il aura son propre bouton dans la barre des menus.",
        "It gets its own button in the menu bar.",
    )));
    alert.addButtonWithTitle(&NSString::from_str(t("Créer", "Create")));
    alert.addButtonWithTitle(&NSString::from_str(t("Annuler", "Cancel")));
    let field = NSTextField::initWithFrame(NSTextField::alloc(mtm), ui::rect(0.0, 0.0, 220.0, 24.0));
    alert.setAccessoryView(Some(&field));
    alert.window().setInitialFirstResponder(Some(&field));
    if alert.runModal() != NSAlertFirstButtonReturn {
        return;
    }
    let name = field.stringValue().to_string().trim().to_string();
    let mut groups = settings::groups();
    if name.is_empty() || groups.iter().any(|g| g.name == name) {
        return;
    }
    let symbol = settings::SYMBOLS[groups.len() % settings::SYMBOLS.len()].to_string();
    groups.push(Group { name, symbol });
    settings::set_groups(&groups);
    app::with(|app| {
        app.settings_changed();
        app.window.fill(app.mtm);
    });
}

fn hide_menus(page: &mut Page) {
    page.flag(
        t("Masquer les menus des apps", "Hide app menus"),
        Some(t(
            "Fichier, Édition… reviennent quand vous passez le pointeur sur le nom de l'app ou juste à sa droite.",
            "File, Edit… come back when you point at the app's name or just to its right.",
        )),
        Flag::HideMenus,
    );
}

fn wheel(page: &mut Page) {
    page.flag(
        t("Régler le volume du Mac à la molette", "Set the Mac's volume with the wheel"),
        Some(t(
            "Tournez la molette au-dessus de l'icône du son de macOS, dans la barre des menus.",
            "Turn the wheel over the macOS sound icon in the menu bar.",
        )),
        Flag::Wheel,
    );
}

fn show_calendar(page: &mut Page) {
    page.flag(
        t("Calendrier", "Calendar"),
        Some(t("La date du jour, et le mois en un clic.", "Today's date, and the month in one click.")),
        Flag::Calendar,
    );
}

fn center(page: &mut Page) {
    let detail = if app::blocked() {
        t(
            "Un clic ouvre le mois. Cette version de macOS garde aussi son heure à droite.",
            "Click it for the month. This version of macOS also keeps its own clock on the right.",
        )
    } else {
        t(
            "À la place de l'heure de macOS. Un clic ouvre le mois, un clic droit les notifications.",
            "Instead of the macOS clock. Click it for the month, right-click for notifications.",
        )
    };
    page.flag(t("Date et heure au centre", "Centered date and time"), Some(detail), Flag::Center);
}

/// Masquer ce bouton n'arrête rien.
fn sound_button(page: &mut Page) {
    if Flag::Sound.get() {
        page.flag(
            t("Bouton du volume des apps", "App volume button"),
            Some(t(
                "Masqué, vos volumes restent appliqués. Les curseurs sont aussi dans l'onglet Son.",
                "When hidden, your volumes still apply. The sliders are also in the Sound tab.",
            )),
            Flag::SoundButton,
        );
    }
}

fn app_volumes(page: &mut Page) {
    page.flag(
        t("Volume de chaque app", "Volume of each app"),
        Some(t(
            "Désactivé, toutes les apps retrouvent leur volume normal.",
            "When off, every app goes back to its normal volume.",
        )),
        Flag::Sound,
    );
}

fn general(mtm: MainThreadMarker) -> Retained<NSStackView> {
    let mut page = Page::new(mtm);
    page.title(t("Dans la barre des menus", "In the menu bar"));
    page.flag(
        t("Icône de Passerelle", "Passerelle icon"),
        Some(t(
            "Si vous la masquez, rouvrez l'app pour retrouver cette fenêtre.",
            "If you hide it, open the app again to get back to this window.",
        )),
        Flag::Icon,
    );
    show_calendar(&mut page);
    center(&mut page);
    sound_button(&mut page);
    page.title(t("Fonctions", "Features"));
    if sky::is_golden_gate() {
        page.flag(t("Replier des icônes", "Fold icons"), None, Flag::Tidy);
    }
    page.flag(t("Masquer les menus des apps", "Hide app menus"), None, Flag::HideMenus);
    page.flag(t("Volume de chaque app", "Volume of each app"), None, Flag::Sound);
    page.flag(t("Volume du Mac à la molette", "Mac volume with the wheel"), None, Flag::Wheel);
    page.flag(t("Inverser la molette de la souris", "Reverse the mouse wheel"), None, Flag::MouseVertical);
    page.title("Passerelle");
    page.switch(t("Ouvrir au démarrage", "Open at login"), None, login::enabled(), |_| {
        if let (Err(message), Some(mtm)) = (login::toggle(), MainThreadMarker::new()) {
            let alert = NSAlert::new(mtm);
            alert.setMessageText(&NSString::from_str(t(
                "Réglage impossible",
                "Could not change this setting",
            )));
            alert.setInformativeText(&NSString::from_str(&message));
            alert.runModal();
        }
        refill();
    });
    let site = ui::button(t("Site web", "Website"), mtm, || permissions::open(app::WEBSITE));
    let quit = ui::button(t("Quitter", "Quit"), mtm, || app::with(|app| app.quit()));
    page.row(&format!("Version {}", env!("CARGO_PKG_VERSION")), None, &[&site, &quit]);
    page.finish()
}

fn menus(mtm: MainThreadMarker) -> Retained<NSStackView> {
    let mut page = Page::new(mtm);
    hide_menus(&mut page);
    page.missing(
        permissions::accessibility(),
        t("L'accessibilité permet de savoir où sont les menus.", "Accessibility tells where the menus are."),
        permissions::request_accessibility,
    );
    page.missing(
        permissions::screen(),
        t(
            "L'enregistrement de l'écran permet de copier votre fond d'écran par-dessus les menus. Rien n'est enregistré.",
            "Screen Recording is used to copy your wallpaper over the menus. Nothing is saved.",
        ),
        permissions::request_screen,
    );
    if !permissions::screen() {
        let again = ui::button(t("Relancer", "Relaunch"), mtm, || {
            permissions::relaunch();
            app::with(|app| app.quit());
        });
        page.row(
            t("Relancer Passerelle", "Relaunch Passerelle"),
            Some(t("macOS le demande après l'autorisation.", "macOS needs it once permission is given.")),
            &[&again],
        );
    }
    page.finish()
}

fn scrolling(mtm: MainThreadMarker) -> Retained<NSStackView> {
    let mut page = Page::new(mtm);
    page.missing(
        permissions::accessibility(),
        t(
            "L'accessibilité permet d'inverser le défilement.",
            "Accessibility is needed to reverse scrolling.",
        ),
        permissions::request_accessibility,
    );
    if app::conflict() {
        page.note(t(
            "Scroll Reverser est ouvert : Passerelle le laisse faire, sinon le sens serait inversé deux fois.",
            "Scroll Reverser is running: Passerelle leaves scrolling to it, or it would be reversed twice.",
        ));
    }
    page.title(t("Souris", "Mouse"));
    page.flag(t("Inverser le défilement vertical", "Reverse vertical scrolling"), None, Flag::MouseVertical);
    page.flag(
        t("Inverser le défilement horizontal", "Reverse horizontal scrolling"),
        None,
        Flag::MouseHorizontal,
    );
    let popup = NSPopUpButton::new(mtm);
    popup.addItemWithTitle(&NSString::from_str(t("Réglage de macOS", "macOS default")));
    for lines in 1..=10 {
        let unit = if lines == 1 { t("ligne", "line") } else { t("lignes", "lines") };
        popup.addItemWithTitle(&NSString::from_str(&format!("{lines} {unit}")));
    }
    popup.selectItemAtIndex(settings::step() as isize);
    ui::on(&*popup, |p: &NSPopUpButton| {
        settings::set_step(p.indexOfSelectedItem() as i64);
        app::with(|app| app.settings_changed());
    });
    page.row(t("Un cran lent de molette", "One slow wheel notch"), None, &[&popup]);
    page.title(t("Trackpad et Magic Mouse", "Trackpad and Magic Mouse"));
    page.flag(t("Inverser le défilement vertical", "Reverse vertical scrolling"), None, Flag::PadVertical);
    page.flag(
        t("Inverser le défilement horizontal", "Reverse horizontal scrolling"),
        None,
        Flag::PadHorizontal,
    );
    page.note(t(
        "« Inverser » s'entend par rapport au réglage « Défilement naturel » de macOS.",
        "“Reverse” is relative to the “Natural scrolling” setting in macOS.",
    ));
    page.finish()
}

fn sound(mtm: MainThreadMarker) -> Retained<NSStackView> {
    let mut page = Page::new(mtm);
    page.title(t("Volume du Mac", "Mac volume"));
    wheel(&mut page);
    page.missing(
        permissions::accessibility(),
        t("L'accessibilité permet de lire la molette.", "Accessibility is needed to read the wheel."),
        permissions::request_accessibility,
    );
    page.title(t("Volume des apps", "App volume"));
    app_volumes(&mut page);
    sound_button(&mut page);
    page.missing(
        sky::audio_grant() != sky::Grant::No,
        t("macOS refuse l'accès au son.", "macOS denies access to audio."),
        || permissions::open_settings("Privacy_AudioCapture"),
    );
    page.close();
    if Flag::Sound.get() && sky::audio_grant() != sky::Grant::No {
        page.rows = mixer::rows(TEXT, mtm);
    }
    page.note(t(
        "Au premier réglage, macOS demande l'accès au son du système : Passerelle rejoue le son de l'app, plus bas. Une app laissée à 100 % n'est pas touchée.",
        "The first time, macOS asks for access to system audio: Passerelle replays the app's sound at a lower volume. An app left at 100% is not touched.",
    ));
    page.finish()
}

fn agenda(mtm: MainThreadMarker) -> Retained<NSStackView> {
    let mut page = Page::new(mtm);
    show_calendar(&mut page);
    center(&mut page);
    page.flag(t("Numéros de semaine", "Week numbers"), None, Flag::Weeks);
    page.switch(
        t("Mes rendez-vous", "My events"),
        Some(t(
            "Ils viennent de l'app Calendrier de macOS, comptes Google compris s'ils y sont ajoutés.",
            "They come from the macOS Calendar app, including Google accounts added to it.",
        )),
        Flag::Events.get(),
        |on| if on { calendar::request() } else { Flag::Events.set(false) },
    );
    page.finish()
}
