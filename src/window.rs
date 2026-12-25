//! Fenêtre des réglages, un onglet par fonction.

use crate::icons::{self, Found};
use crate::lang::t;
use crate::settings::{self, Flag, Group};
use crate::ui::{self, checkbox, fix_height, fix_width, label, note, stack};
use crate::{app, calendar, login, permissions, sky};
use dispatch2::{DispatchQoS, DispatchQueue, GlobalQueueIdentifier};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSApplication, NSAutoresizingMaskOptions, NSControlStateValueOff, NSControlStateValueOn,
    NSImageView, NSPopUpButton, NSScrollView, NSTabViewController, NSTabViewControllerTabStyle, NSTabViewItem,
    NSTextField, NSView, NSViewController, NSWindow, NSWindowStyleMask, NSWindowToolbarStyle, NSWorkspace,
};
use objc2_foundation::NSString;
use std::cell::{OnceCell, RefCell};

const WIDTH: f64 = 560.0;
const HEIGHT: f64 = 440.0;
const TEXT: f64 = WIDTH - 40.0;

#[derive(Default)]
pub struct Settings {
    window: OnceCell<Retained<NSWindow>>,
    tabs: OnceCell<Retained<NSTabViewController>>,
    found: RefCell<Vec<Found>>,
}

fn tab_names() -> [(&'static str, &'static str); 6] {
    [
        (t("Icônes", "Icons"), "menubar.rectangle"),
        (t("Menus", "Menus"), "filemenu.and.selection"),
        (t("Défilement", "Scrolling"), "computermouse"),
        (t("Son", "Sound"), "slider.horizontal.3"),
        (t("Calendrier", "Calendar"), "calendar"),
        (t("Général", "General"), "gearshape"),
    ]
}

struct Page {
    lines: Vec<Retained<NSView>>,
    mtm: MainThreadMarker,
}

impl Page {
    fn new(mtm: MainThreadMarker) -> Self {
        Self { lines: Vec::new(), mtm }
    }

    fn add(&mut self, view: &NSView) {
        self.lines.push(view.retain());
    }

    fn title(&mut self, text: &str) {
        self.add(&label(text, 13.0, true, self.mtm));
    }

    fn note(&mut self, text: &str) {
        self.add(&note(text, TEXT, self.mtm));
    }

    fn flag(&mut self, text: &str, flag: Flag) {
        self.add(&checkbox(text, flag.get(), self.mtm, move |on| {
            flag.set(on);
            app::with(|app| app.settings_changed());
        }));
    }

    /// Rappel d'une autorisation manquante, avec le bouton pour l'accorder.
    fn missing(&mut self, granted: bool, why: &str, ask: fn()) {
        if granted {
            return;
        }
        let mark = NSImageView::new(self.mtm);
        mark.setImage(ui::image("exclamationmark.triangle.fill", "").as_deref());
        mark.setContentTintColor(Some(&objc2_app_kit::NSColor::systemOrangeColor()));
        let text = note(why, TEXT - 150.0, self.mtm);
        let button = ui::button(t("Autoriser…", "Allow…"), self.mtm, ask);
        self.add(&stack(false, 8.0, &[&mark, &text, &button], self.mtm));
    }

    fn finish(self) -> Retained<NSView> {
        let views: Vec<&NSView> = self.lines.iter().map(|l| &**l).collect();
        let whole = stack(true, 10.0, &views, self.mtm);
        ui::pad(&whole, 20.0);
        let page = NSView::new(self.mtm);
        whole.setTranslatesAutoresizingMaskIntoConstraints(false);
        page.addSubview(&whole);
        whole.topAnchor().constraintEqualToAnchor(&page.topAnchor()).setActive(true);
        whole.leadingAnchor().constraintEqualToAnchor(&page.leadingAnchor()).setActive(true);
        page
    }
}

impl Settings {
    pub fn show(&self, mtm: MainThreadMarker) {
        let window = self.window.get_or_init(|| {
            // Les onglets habituels des réglages de macOS, dans la barre d'outils.
            let tabs = NSTabViewController::new(mtm);
            tabs.setTabStyle(NSTabViewControllerTabStyle::Toolbar);
            tabs.setCanPropagateSelectedChildViewControllerTitle(false);
            for (name, symbol) in tab_names() {
                let page = NSViewController::new(mtm);
                let area = ui::rect(0.0, 0.0, WIDTH, HEIGHT);
                page.setView(&NSView::initWithFrame(NSView::alloc(mtm), area));
                page.setPreferredContentSize(area.size);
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
        let pages =
            [self.icons(mtm), menus(mtm), scrolling(mtm), sound(mtm), agenda(mtm), general(mtm)];
        for (item, page) in tabs.tabViewItems().iter().zip(pages) {
            let Some(area) = item.viewController(mtm).map(|c| c.view()) else { continue };
            for old in area.subviews().iter() {
                old.removeFromSuperview();
            }
            page.setFrame(area.bounds());
            page.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
            );
            area.addSubview(&page);
        }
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
        let queue = DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(DispatchQoS::UserInitiated));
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

    fn icons(&self, mtm: MainThreadMarker) -> Retained<NSView> {
        let mut page = Page::new(mtm);
        if !sky::is_golden_gate() {
            page.note(t(
                "Ranger les icônes demande macOS 27.",
                "Tidying icons needs macOS 27.",
            ));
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
        page.note(t(
            "Une icône favorite reste visible. Les autres se déplient quand vous survolez le bouton de Passerelle, ou celui de leur groupe.",
            "A favorite icon stays visible. The others unfold when you point at the Passerelle button, or at their group's.",
        ));
        page.missing(
            permissions::accessibility(),
            t("L'accessibilité permet de trouver les icônes.", "Accessibility lets Passerelle find the icons."),
            permissions::request_accessibility,
        );

        let groups = settings::groups();
        let mut rows: Vec<Retained<NSView>> = Vec::new();
        for app in self.found.borrow().iter() {
            // Le service qui affiche Siri a une icône vide.
            let siri = if app.id == "com.apple.systemuiserver" { ui::image("siri", "") } else { None };
            let picture = siri.unwrap_or_else(|| {
                NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(&app.path))
            });
            let picture = NSImageView::imageViewWithImage(&picture, mtm);
            rows.push(place(&app.id, &app.name, &picture, &groups, icons::in_applications(&app.path), mtm));
        }
        for (number, fr, en, symbol) in icons::SYSTEM {
            let picture = NSImageView::new(mtm);
            picture.setImage(ui::image(symbol, "").as_deref());
            rows.push(place(&icons::system_id(number), t(fr, en), &picture, &groups, true, mtm));
        }
        let views: Vec<&NSView> = rows.iter().map(|r| &**r).collect();
        let list = stack(true, 6.0, &views, mtm);
        page.add(&scrolled(&list, TEXT, 190.0, mtm));

        page.title(t("Groupes", "Groups"));
        for (index, group) in groups.iter().enumerate() {
            page.add(&group_row(index, group, mtm));
        }
        page.add(&ui::button(t("Nouveau groupe…", "New group…"), mtm, new_group));
        page.finish()
    }
}

/// Liste défilante, qui commence en haut.
fn scrolled(list: &NSView, width: f64, height: f64, mtm: MainThreadMarker) -> Retained<NSScrollView> {
    let scroll = NSScrollView::new(mtm);
    scroll.setHasVerticalScroller(true);
    scroll.setDrawsBackground(false);
    list.setTranslatesAutoresizingMaskIntoConstraints(false);
    scroll.setDocumentView(Some(list));
    let clip = scroll.contentView();
    list.leadingAnchor().constraintEqualToAnchor(&clip.leadingAnchor()).setActive(true);
    list.widthAnchor().constraintEqualToConstant(width - 16.0).setActive(true);
    // Plus courte que le cadre, la liste tomberait sinon en bas.
    list.heightAnchor().constraintGreaterThanOrEqualToConstant(height).setActive(true);
    fix_width(&scroll, width);
    fix_height(&scroll, height);
    let top = list.fittingSize().height - height;
    if top > 0.0 && !list.isFlipped() {
        list.layoutSubtreeIfNeeded();
        clip.scrollToPoint(objc2_core_foundation::CGPoint::new(0.0, top));
        scroll.reflectScrolledClipView(&clip);
    }
    scroll
}

/// Une icône et sa place.
fn place(
    id: &str,
    name: &str,
    picture: &NSImageView,
    groups: &[Group],
    keepable: bool,
    mtm: MainThreadMarker,
) -> Retained<NSView> {
    fix_width(picture, 20.0);
    fix_height(picture, 20.0);
    let title = label(name, 13.0, false, mtm);
    let popup = NSPopUpButton::new(mtm);
    popup.addItemWithTitle(&NSString::from_str(t("★ Favori", "★ Favorite")));
    popup.addItemWithTitle(&NSString::from_str(t("Repliée", "Folded")));
    for group in groups {
        // Titre provisoire : `addItemWithTitle` fusionnerait un groupe nommé comme un choix fixe.
        popup.addItemWithTitle(&NSString::from_str(&format!("groupe {}", group.name)));
        if let Some(item) = popup.lastItem() {
            item.setTitle(&NSString::from_str(&group.name));
        }
    }
    let current = settings::places().get(id).cloned();
    let index = match &current {
        None => 0,
        Some(group) => groups.iter().position(|g| g.name == *group).map_or(1, |i| i + 2),
    };
    popup.selectItemAtIndex(index as isize);
    let names: Vec<String> = groups.iter().map(|g| g.name.clone()).collect();
    let key = id.to_string();
    ui::on(&*popup, move |p: &NSPopUpButton| {
        let place = match p.indexOfSelectedItem() {
            ..=0 => None,
            1 => Some(""),
            index => names.get(index as usize - 2).map(String::as_str),
        };
        settings::set_place(&key, place);
        app::with(|app| app.settings_changed());
    });
    fix_width(&popup, 150.0);
    let mut parts: Vec<&NSView> = vec![picture, &title];
    let space = ui::spacer(mtm);
    parts.push(&space);
    let warning = NSImageView::new(mtm);
    if !keepable {
        warning.setImage(ui::image("exclamationmark.triangle", "").as_deref());
        warning.setToolTip(Some(&NSString::from_str(t(
            "Cette app n'est pas dans le dossier Applications : macOS masque son icône dès qu'une autre est repliée.",
            "This app is not in the Applications folder: macOS hides its icon whenever another one is folded.",
        ))));
        parts.push(&warning);
    }
    parts.push(&popup);
    let row = stack(false, 8.0, &parts, mtm);
    fix_width(&row, TEXT - 24.0);
    let view: &NSView = &row;
    view.retain()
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
    let name = label(&group.name, 13.0, false, mtm);
    let removed = group.name.clone();
    let remove = ui::symbol_button("trash", t("Supprimer ce groupe", "Remove this group"), mtm, move || {
        settings::remove_group(&removed);
        app::with(|app| {
            app.settings_changed();
            app.window.fill(app.mtm);
        });
    });
    let row = stack(false, 8.0, &[&popup, &name, &remove], mtm);
    let view: &NSView = &row;
    view.retain()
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

fn menus(mtm: MainThreadMarker) -> Retained<NSView> {
    let mut page = Page::new(mtm);
    page.flag(
        t("Masquer les menus des apps (Fichier, Édition…)", "Hide app menus (File, Edit…)"),
        Flag::HideMenus,
    );
    page.note(t(
        "Ils reviennent quand vous passez le pointeur sur le nom de l'app ou juste à sa droite.",
        "They come back when you point at the app's name or just to its right.",
    ));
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
        page.add(&ui::button(t("Relancer Passerelle", "Relaunch Passerelle"), mtm, || {
            permissions::relaunch();
            app::with(|app| app.quit());
        }));
    }
    page.finish()
}

fn scrolling(mtm: MainThreadMarker) -> Retained<NSView> {
    let mut page = Page::new(mtm);
    page.missing(
        permissions::accessibility(),
        t("L'accessibilité permet d'inverser le défilement.", "Accessibility is needed to reverse scrolling."),
        permissions::request_accessibility,
    );
    if app::conflict() {
        page.note(t(
            "Scroll Reverser est ouvert : Passerelle le laisse faire, sinon le sens serait inversé deux fois.",
            "Scroll Reverser is running: Passerelle leaves scrolling to it, or it would be reversed twice.",
        ));
    }
    page.title(t("Souris", "Mouse"));
    page.flag(t("Inverser le défilement vertical", "Reverse vertical scrolling"), Flag::MouseVertical);
    page.flag(t("Inverser le défilement horizontal", "Reverse horizontal scrolling"), Flag::MouseHorizontal);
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
    let title = label(t("Un cran lent de molette :", "One slow wheel notch:"), 13.0, false, mtm);
    page.add(&stack(false, 8.0, &[&title, &popup], mtm));
    page.title(t("Trackpad et Magic Mouse", "Trackpad and Magic Mouse"));
    page.flag(t("Inverser le défilement vertical", "Reverse vertical scrolling"), Flag::PadVertical);
    page.flag(t("Inverser le défilement horizontal", "Reverse horizontal scrolling"), Flag::PadHorizontal);
    page.note(t(
        "« Inverser » s'entend par rapport au réglage « Défilement naturel » de macOS.",
        "“Reverse” is relative to the “Natural scrolling” setting in macOS.",
    ));
    page.finish()
}

fn sound(mtm: MainThreadMarker) -> Retained<NSView> {
    let mut page = Page::new(mtm);
    page.flag(t("Régler le volume de chaque app", "Set the volume of each app"), Flag::Sound);
    page.note(t(
        "Cliquez sur le bouton de Passerelle dans la barre des menus pour voir les curseurs. Au premier réglage, macOS demande l'accès au son du système : Passerelle rejoue le son de l'app, plus bas. Une app laissée à 100 % n'est pas touchée.",
        "Click the Passerelle button in the menu bar to see the sliders. The first time, macOS asks for access to system audio: Passerelle replays the app's sound at a lower volume. An app left at 100% is not touched.",
    ));
    page.missing(
        sky::audio_grant() != sky::Grant::No,
        t("macOS refuse l'accès au son.", "macOS denies access to audio."),
        || permissions::open_settings("Privacy_AudioCapture"),
    );
    page.finish()
}

fn agenda(mtm: MainThreadMarker) -> Retained<NSView> {
    let mut page = Page::new(mtm);
    page.flag(t("Afficher le calendrier dans la barre des menus", "Show the calendar in the menu bar"), Flag::Calendar);
    page.flag(t("Numéros de semaine", "Week numbers"), Flag::Weeks);
    page.add(&checkbox(t("Mes rendez-vous", "My events"), Flag::Events.get(), mtm, |on| {
        if on { calendar::request() } else { Flag::Events.set(false) }
    }));
    page.note(t(
        "Les rendez-vous viennent de l'app Calendrier de macOS, comptes Google compris s'ils y sont ajoutés.",
        "Events come from the macOS Calendar app, including Google accounts added to it.",
    ));
    page.finish()
}

fn general(mtm: MainThreadMarker) -> Retained<NSView> {
    let mut page = Page::new(mtm);
    let open = checkbox(t("Ouvrir au démarrage", "Open at login"), login::enabled(), mtm, |_| {
        if let (Err(message), Some(mtm)) = (login::toggle(), MainThreadMarker::new()) {
            let alert = NSAlert::new(mtm);
            alert.setMessageText(&NSString::from_str(t("Réglage impossible", "Could not change this setting")));
            alert.setInformativeText(&NSString::from_str(&message));
            alert.runModal();
        }
        app::with(|app| app.window.fill(app.mtm));
    });
    open.setState(if login::enabled() { NSControlStateValueOn } else { NSControlStateValueOff });
    page.add(&open);
    page.add(&note(&format!("Passerelle {}", env!("CARGO_PKG_VERSION")), TEXT, mtm));
    page.add(&ui::button("passerelle.toevenstay.com", mtm, || permissions::open(app::WEBSITE)));
    page.finish()
}
