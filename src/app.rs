use std::cell::{Cell, RefCell};
use std::net::Ipv4Addr;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk4 as gtk;
use libadwaita as adw;

use adw::prelude::*;
use gio::prelude::*;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use network_scanner::model::{self, Row};
use network_scanner::netinfo;
use network_scanner::range::{self, Range};
use network_scanner::scan::{self, ScanConfig, ScanEvent};
use network_scanner::settings::Settings;
use network_scanner::store::Results;

use crate::ui;

const DEFAULT_PREFIX: u8 = 24;
const DEFAULT_NETWORK: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 0);

#[derive(Clone)]
struct Ui {
    window: adw::ApplicationWindow,
    from_entry: gtk::Entry,
    to_entry: gtk::Entry,
    mask_dropdown: gtk::DropDown,
    start_button: gtk::Button,
    settings_button: gtk::Button,
    status: gtk::Label,
    progress: gtk::ProgressBar,
    counts: gtk::Label,
    warning: gtk::Label,
    column_view: gtk::ColumnView,
    selection: gtk::SingleSelection,
}

struct State {
    results: Rc<RefCell<Results>>,
    settings: Rc<RefCell<Settings>>,
    scanning: Cell<bool>,
    cancel: RefCell<Option<CancellationToken>>,
    started: RefCell<Option<Instant>>,
}

pub fn activate(app: &adw::Application) {
    let state = Rc::new(State {
        results: Rc::new(RefCell::new(Results::new())),
        settings: Rc::new(RefCell::new(Settings::load())),
        scanning: Cell::new(false),
        cancel: RefCell::new(None),
        started: RefCell::new(None),
    });

    ui::settings::apply_theme(state.settings.borrow().theme);

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Network Scanner")
        .default_width(1120)
        .default_height(680)
        .build();

    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&adw::WindowTitle::new("Network Scanner", "LAN scan")));
    let settings_button = gtk::Button::from_icon_name("emblem-system-symbolic");
    settings_button.set_tooltip_text(Some("Settings"));
    header.pack_end(&settings_button);

    let from_entry = gtk::Entry::new();
    from_entry.set_width_chars(15);
    from_entry.set_max_width_chars(15);
    from_entry.set_placeholder_text(Some("192.168.1.0"));
    from_entry.set_tooltip_text(Some("First IPv4 address"));

    let to_entry = gtk::Entry::new();
    to_entry.set_width_chars(15);
    to_entry.set_max_width_chars(15);
    to_entry.set_placeholder_text(Some("192.168.1.255"));
    to_entry.set_tooltip_text(Some("Last IPv4 address"));

    let mask_dropdown = mask_dropdown();

    let start_button = gtk::Button::with_label("Start");
    start_button.add_css_class("suggested-action");
    start_button.set_tooltip_text(Some("Start or stop scanning"));

    let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    toolbar.add_css_class("toolbar-row");
    toolbar.append(&gtk::Label::new(Some("IP range:")));
    toolbar.append(&from_entry);
    toolbar.append(&gtk::Label::new(Some("to")));
    toolbar.append(&to_entry);
    toolbar.append(&gtk::Label::new(Some("Mask")));
    toolbar.append(&mask_dropdown);
    start_button.set_margin_start(8);
    toolbar.append(&start_button);

    let results = state.results.clone();
    let (table, column_view, selection) = ui::results::build(results.borrow().list());

    let status = gtk::Label::new(Some("Ready"));
    status.set_xalign(0.0);

    let progress = gtk::ProgressBar::new();
    progress.set_show_text(false);
    progress.set_hexpand(true);
    progress.set_valign(gtk::Align::Center);
    progress.set_fraction(0.0);

    let warning = gtk::Label::new(None);
    warning.add_css_class("status-warning");
    warning.set_ellipsize(gtk::pango::EllipsizeMode::End);
    warning.set_visible(false);

    let counts = gtk::Label::new(None);
    counts.set_xalign(1.0);

    let status_bar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    status_bar.add_css_class("status-bar");
    status_bar.append(&status);
    status_bar.append(&progress);
    status_bar.append(&warning);
    status_bar.append(&counts);

    let detected = netinfo::detect();
    let prefix = detected.map(|net| net.prefix).unwrap_or(DEFAULT_PREFIX);
    let initial_range = detected
        .map(|net| Range::from_network(net.ip, net.prefix))
        .unwrap_or_else(|| Range::from_network(DEFAULT_NETWORK, DEFAULT_PREFIX));
    from_entry.set_text(&initial_range.from.to_string());
    to_entry.set_text(&initial_range.to.to_string());
    mask_dropdown.set_selected(prefix_index(prefix));
    counts.set_text(&format!("{} addresses", initial_range.len()));

    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&toolbar);
    content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    content.append(&table);
    content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    content.append(&status_bar);

    let toolbar_view = adw::ToolbarView::new();
    toolbar_view.add_top_bar(&header);
    toolbar_view.set_content(Some(&content));
    window.set_content(Some(&toolbar_view));

    let ui = Ui {
        window,
        from_entry,
        to_entry,
        mask_dropdown,
        start_button,
        settings_button,
        status,
        progress,
        counts,
        warning,
        column_view,
        selection,
    };

    wire_handlers(&ui, &state);
    setup_row_menu(&ui, &state);
    setup_shortcuts(&ui);
    #[cfg(debug_assertions)]
    if std::env::var_os("NETWORK_SCANNER_DEMO").is_some() {
        seed_demo(&ui, &state);
    }
    ui.window.present();
}

fn wire_handlers(ui: &Ui, state: &Rc<State>) {
    {
        let button = ui.start_button.clone();
        let ui = ui.clone();
        let state = state.clone();
        button.connect_clicked(move |_| {
            if state.scanning.get() {
                stop_scan(&ui, &state);
            } else {
                start_scan(&ui, &state);
            }
        });
    }

    for entry in [ui.from_entry.clone(), ui.to_entry.clone()] {
        let ui_activate = ui.clone();
        let state_activate = state.clone();
        entry.connect_activate(move |_| {
            commit_range(&ui_activate, &state_activate);
        });
        let controller = gtk::EventControllerFocus::new();
        let ui_leave = ui.clone();
        let state_leave = state.clone();
        controller.connect_leave(move |_| {
            commit_range(&ui_leave, &state_leave);
        });
        entry.add_controller(controller);
    }

    {
        let dropdown = ui.mask_dropdown.clone();
        let ui = ui.clone();
        let state = state.clone();
        dropdown.connect_selected_notify(move |dropdown| {
            apply_mask(&ui, &state, index_prefix(dropdown.selected()));
        });
    }

    for entry in [ui.from_entry.clone(), ui.to_entry.clone()] {
        let ui = ui.clone();
        let state = state.clone();
        entry.connect_changed(move |_| {
            update_idle_counts(&ui, &state);
        });
    }

    {
        let button = ui.settings_button.clone();
        let ui = ui.clone();
        let state = state.clone();
        button.connect_clicked(move |_| {
            let status = ui.status.clone();
            ui::settings::open(&ui.window, state.settings.clone(), move |message| {
                status.set_text(&message);
            });
        });
    }

    {
        let state = state.clone();
        ui.window.connect_close_request(move |_| {
            if let Some(cancel) = state.cancel.borrow().as_ref() {
                cancel.cancel();
            }
            glib::Propagation::Proceed
        });
    }
}

fn read_range(ui: &Ui) -> Option<Range> {
    let from = range::parse_ip(&ui.from_entry.text())?;
    let to = range::parse_ip(&ui.to_entry.text())?;
    Range::checked(from, to)
}

fn commit_range(ui: &Ui, state: &State) -> bool {
    if state.scanning.get() {
        return false;
    }
    let from = range::parse_ip(&ui.from_entry.text());
    let to = range::parse_ip(&ui.to_entry.text());
    set_entry_error(&ui.from_entry, from.is_none());
    set_entry_error(&ui.to_entry, to.is_none());
    let (Some(from), Some(to)) = (from, to) else {
        return false;
    };
    if from > to {
        set_entry_error(&ui.to_entry, true);
        ui.status.set_text("Range end is below its start");
        return false;
    }
    ui.from_entry.set_text(&from.to_string());
    ui.to_entry.set_text(&to.to_string());
    clear_status_message(ui);
    update_idle_counts(ui, state);
    true
}

fn clear_status_message(ui: &Ui) {
    let text = ui.status.text();
    if text == "Range end is below its start" || text == "Enter a valid IPv4 range" {
        ui.status.set_text("Ready");
    }
}

fn apply_mask(ui: &Ui, state: &State, prefix: u8) {
    if state.scanning.get() {
        return;
    }
    let Some(from) = range::parse_ip(&ui.from_entry.text()) else {
        set_entry_error(&ui.from_entry, true);
        return;
    };
    set_entry_error(&ui.from_entry, false);
    let range = Range::from_network(from, prefix);
    ui.from_entry.set_text(&range.from.to_string());
    ui.to_entry.set_text(&range.to.to_string());
    set_entry_error(&ui.to_entry, false);
    clear_status_message(ui);
    update_idle_counts(ui, state);
}

fn mask_dropdown() -> gtk::DropDown {
    let labels: Vec<String> = (range::COMMON_PREFIX_MIN..=32)
        .map(range::mask_label)
        .collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let dropdown = gtk::DropDown::from_strings(&labels);
    dropdown.set_tooltip_text(Some("Netmask; changing it rewrites From and To"));
    dropdown
}

fn prefix_index(prefix: u8) -> u32 {
    u32::from(prefix.clamp(range::COMMON_PREFIX_MIN, 32) - range::COMMON_PREFIX_MIN)
}

fn index_prefix(index: u32) -> u8 {
    let max = u32::from(32 - range::COMMON_PREFIX_MIN);
    range::COMMON_PREFIX_MIN + index.min(max) as u8
}

fn set_entry_error(entry: &gtk::Entry, invalid: bool) {
    if invalid {
        entry.add_css_class("error");
    } else {
        entry.remove_css_class("error");
    }
}

fn update_idle_counts(ui: &Ui, state: &State) {
    if state.scanning.get() {
        return;
    }
    match read_range(ui) {
        Some(range) => ui.counts.set_text(&format!("{} addresses", range.len())),
        None => ui.counts.set_text(""),
    }
}

fn start_scan(ui: &Ui, state: &Rc<State>) {
    if state.scanning.get() {
        return;
    }
    if !commit_range(ui, state) {
        ui.status.set_text("Enter a valid IPv4 range");
        return;
    }
    let Some(range) = read_range(ui) else {
        return;
    };
    let config = {
        let settings = state.settings.borrow();
        ScanConfig {
            ports: settings.ports.clone(),
            connect_timeout: Duration::from_millis(settings.connect_timeout_ms),
        }
    };
    let generation = state.results.borrow_mut().start_scan(range);

    let (tx, mut rx) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    *state.cancel.borrow_mut() = Some(cancel.clone());
    state.scanning.set(true);
    *state.started.borrow_mut() = Some(Instant::now());

    ui.start_button.set_label("Stop");
    ui.start_button.remove_css_class("suggested-action");
    ui.start_button.set_sensitive(true);
    ui.from_entry.set_sensitive(false);
    ui.to_entry.set_sensitive(false);
    ui.mask_dropdown.set_sensitive(false);
    ui.settings_button.set_sensitive(false);
    ui.status.set_text("Scanning…");
    ui.progress.set_fraction(0.0);
    ui.warning.set_visible(false);
    ui.warning.set_text("");
    ui.counts
        .set_text(&format!("IPs: {}   alive: 0   open: 0", range.len()));

    let thread_tx = tx.clone();
    std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(error) => {
                eprintln!("cannot start scan runtime: {error}");
                let _ = thread_tx.send(ScanEvent::Finished {
                    completed: false,
                    done: 0,
                    total: range.len(),
                    alive: 0,
                    open: 0,
                });
                return;
            }
        };
        runtime.block_on(scan::run_scan(range, config, generation, thread_tx, cancel));
    });
    drop(tx);

    let ui = ui.clone();
    let state = state.clone();
    glib::spawn_future_local(async move {
        let mut total = 0u64;
        while let Some(event) = rx.recv().await {
            match event {
                ScanEvent::Started { total: scanned, .. } => {
                    total = scanned;
                    ui.progress.set_fraction(0.0);
                }
                ScanEvent::HostAlive { ip, ping_ms } => {
                    state.results.borrow_mut().host_alive(ip, ping_ms);
                }
                ScanEvent::HostPorts { ip, ports } => {
                    state.results.borrow_mut().set_ports(ip, ports);
                }
                ScanEvent::HostName { ip, name } => {
                    state.results.borrow_mut().set_hostname(ip, name);
                }
                ScanEvent::HostMac { ip, mac, vendor } => {
                    state.results.borrow_mut().set_mac(ip, mac.clone(), vendor);
                    if let Some(mac) = mac {
                        let name = state
                            .settings
                            .borrow()
                            .names
                            .get(&mac.to_lowercase())
                            .cloned();
                        state.results.borrow_mut().set_custom_name(ip, name);
                    }
                }
                ScanEvent::Progress { done, alive, open } => {
                    ui.progress.set_fraction(if total == 0 {
                        0.0
                    } else {
                        done as f64 / total as f64
                    });
                    ui.counts
                        .set_text(&format!("IPs: {total}   alive: {alive}   open: {open}"));
                }
                ScanEvent::Warning(message) => {
                    ui.warning.set_text(&message);
                    ui.warning.set_visible(true);
                }
                ScanEvent::Finished {
                    completed,
                    done,
                    total: scanned,
                    alive,
                    open,
                } => {
                    total = scanned;
                    state.results.borrow_mut().finish_scan(completed);
                    let elapsed = state
                        .started
                        .borrow_mut()
                        .take()
                        .map(|started| started.elapsed())
                        .unwrap_or_default();
                    finish_scan_ui(&ui, &state, completed, done, total, alive, open, elapsed);
                    break;
                }
            }
        }
    });
}

fn finish_scan_ui(
    ui: &Ui,
    state: &State,
    completed: bool,
    done: u64,
    total: u64,
    alive: u64,
    open: u64,
    elapsed: Duration,
) {
    state.scanning.set(false);
    *state.cancel.borrow_mut() = None;
    ui.start_button.set_label("Start");
    ui.start_button.add_css_class("suggested-action");
    ui.start_button.set_sensitive(true);
    ui.from_entry.set_sensitive(true);
    ui.to_entry.set_sensitive(true);
    ui.mask_dropdown.set_sensitive(true);
    ui.settings_button.set_sensitive(true);
    ui.progress.set_fraction(if total == 0 {
        0.0
    } else {
        done as f64 / total as f64
    });
    ui.status.set_text(&if completed {
        format!("Finished in {:.1} s", elapsed.as_secs_f64())
    } else {
        "Stopped".to_string()
    });
    ui.counts
        .set_text(&format!("IPs: {total}   alive: {alive}   open: {open}"));
}

fn stop_scan(ui: &Ui, state: &Rc<State>) {
    if let Some(cancel) = state.cancel.borrow().as_ref() {
        cancel.cancel();
    }
    ui.start_button.set_sensitive(false);
    ui.status.set_text("Stopping…");
}

fn selected_row(selection: &gtk::SingleSelection) -> Option<Row> {
    let position = selection.selected();
    if position == u32::MAX {
        return None;
    }
    let object = selection.item(position)?;
    let boxed = object.downcast::<glib::BoxedAnyObject>().ok()?;
    Some(boxed.borrow::<Row>().clone())
}

fn copy_text(ui: &Ui, text: &str) {
    ui.window.clipboard().set_text(text);
    ui.status.set_text(&format!("Copied {text}"));
}

fn open_in_browser(ui: &Ui, row: &Row) {
    let url = model::browser_url(row);
    match gio::AppInfo::launch_default_for_uri(&url, None::<&gio::AppLaunchContext>) {
        Ok(()) => ui.status.set_text(&format!("Opening {url}")),
        Err(error) => ui
            .status
            .set_text(&format!("Could not open {url}: {error}")),
    }
}

fn focus_is_text(window: &adw::ApplicationWindow) -> bool {
    gtk::prelude::GtkWindowExt::focus(window).is_some_and(|widget| widget.is::<gtk::Editable>())
}

fn setup_row_menu(ui: &Ui, state: &Rc<State>) {
    let menu = gio::Menu::new();
    menu.append(Some("Copy IP"), Some("win.copy-ip"));
    menu.append(Some("Copy hostname"), Some("win.copy-hostname"));
    menu.append(Some("Copy MAC address"), Some("win.copy-mac"));
    menu.append(Some("Set name"), Some("win.set-name"));
    menu.append(Some("Clear name"), Some("win.clear-name"));
    menu.append(Some("Open in browser"), Some("win.open-browser"));

    let copy_ip = gio::SimpleAction::new("copy-ip", None);
    let copy_hostname = gio::SimpleAction::new("copy-hostname", None);
    let copy_mac = gio::SimpleAction::new("copy-mac", None);
    let set_name = gio::SimpleAction::new("set-name", None);
    let clear_name = gio::SimpleAction::new("clear-name", None);
    let open_browser = gio::SimpleAction::new("open-browser", None);
    copy_hostname.set_enabled(false);
    copy_mac.set_enabled(false);
    set_name.set_enabled(false);
    clear_name.set_enabled(false);

    {
        let ui = ui.clone();
        copy_ip.connect_activate(move |_, _| {
            if let Some(row) = selected_row(&ui.selection) {
                copy_text(&ui, &row.ip.to_string());
            }
        });
    }
    {
        let ui = ui.clone();
        copy_hostname.connect_activate(move |_, _| {
            if let Some(row) = selected_row(&ui.selection)
                && let Some(hostname) = row.hostname
            {
                copy_text(&ui, &hostname);
            }
        });
    }
    {
        let ui = ui.clone();
        copy_mac.connect_activate(move |_, _| {
            if let Some(row) = selected_row(&ui.selection)
                && let Some(mac) = row.mac
            {
                copy_text(&ui, &mac);
            }
        });
    }
    {
        let ui = ui.clone();
        let state = state.clone();
        set_name.connect_activate(move |_, _| {
            if selected_row(&ui.selection).is_some() {
                set_name_dialog(&ui, &state);
            }
        });
    }
    {
        let ui = ui.clone();
        let state = state.clone();
        clear_name.connect_activate(move |_, _| {
            if let Some(row) = selected_row(&ui.selection)
                && let Some(mac) = row.mac
            {
                apply_custom_name(&ui, &state, row.ip, &mac, None);
            }
        });
    }
    {
        let ui = ui.clone();
        open_browser.connect_activate(move |_, _| {
            if let Some(row) = selected_row(&ui.selection) {
                open_in_browser(&ui, &row);
            }
        });
    }

    let actions = gio::SimpleActionGroup::new();
    actions.add_action(&copy_ip);
    actions.add_action(&copy_hostname);
    actions.add_action(&copy_mac);
    actions.add_action(&set_name);
    actions.add_action(&clear_name);
    actions.add_action(&open_browser);
    ui.window.insert_action_group("win", Some(&actions));

    {
        let copy_mac = copy_mac.clone();
        let copy_hostname = copy_hostname.clone();
        let set_name = set_name.clone();
        let clear_name = clear_name.clone();
        ui.selection
            .connect_selection_changed(move |selection, _, _| {
                let row = selected_row(selection);
                copy_hostname.set_enabled(row.as_ref().is_some_and(|row| row.hostname.is_some()));
                copy_mac.set_enabled(row.as_ref().is_some_and(|row| row.mac.is_some()));
                set_name.set_enabled(row.as_ref().is_some_and(|row| row.mac.is_some()));
                clear_name.set_enabled(row.as_ref().is_some_and(|row| row.custom_name.is_some()));
            });
    }

    let popover = gtk::PopoverMenu::from_model(Some(&menu));
    popover.set_parent(&ui.column_view);
    popover.set_has_arrow(false);
    popover.set_autohide(true);

    let gesture = gtk::GestureClick::new();
    gesture.set_button(gtk::gdk::BUTTON_SECONDARY);
    {
        let ui = ui.clone();
        let popover = popover.clone();
        let copy_mac = copy_mac.clone();
        let copy_hostname = copy_hostname.clone();
        let set_name = set_name.clone();
        let clear_name = clear_name.clone();
        gesture.connect_pressed(move |gesture, _n, x, y| {
            let Some(row) = selected_row(&ui.selection) else {
                return;
            };
            copy_hostname.set_enabled(row.hostname.is_some());
            copy_mac.set_enabled(row.mac.is_some());
            set_name.set_enabled(row.mac.is_some());
            clear_name.set_enabled(row.custom_name.is_some());
            popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            popover.popup();
            gesture.set_state(gtk::EventSequenceState::Claimed);
        });
    }
    ui.column_view.add_controller(gesture);
}

/// Stores a manual name for the host's MAC address and refreshes the row.
fn apply_custom_name(ui: &Ui, state: &State, ip: Ipv4Addr, mac: &str, name: Option<String>) {
    let key = mac.to_lowercase();
    {
        let mut settings = state.settings.borrow_mut();
        match &name {
            Some(name) => settings.names.insert(key, name.clone()),
            None => settings.names.remove(&key),
        };
    }
    if let Err(error) = state.settings.borrow().save() {
        ui.status.set_text(&format!("Could not save name: {error}"));
        return;
    }
    state.results.borrow_mut().set_custom_name(ip, name);
}

/// Edit dialog for the manual name of the selected host.
#[allow(deprecated)] // gtk::Dialog is deprecated since 4.10 but still the simplest modal.
fn set_name_dialog(ui: &Ui, state: &Rc<State>) {
    let Some(row) = selected_row(&ui.selection) else {
        return;
    };
    let Some(mac) = row.mac.clone() else {
        return;
    };

    let dialog = gtk::Dialog::builder()
        .title("Set name")
        .transient_for(&ui.window)
        .modal(true)
        .build();
    dialog.add_button("Cancel", gtk::ResponseType::Cancel);
    dialog.add_button("Set name", gtk::ResponseType::Ok);
    dialog.set_default_response(gtk::ResponseType::Ok);

    let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
    body.set_margin_top(12);
    body.set_margin_bottom(12);
    body.set_margin_start(12);
    body.set_margin_end(12);
    let hint = gtk::Label::new(Some(&format!("Name for {} ({mac})", row.ip)));
    hint.set_xalign(0.0);
    let entry = gtk::Entry::new();
    entry.set_text(row.custom_name.as_deref().unwrap_or(""));
    entry.set_hexpand(true);
    body.append(&hint);
    body.append(&entry);
    dialog.content_area().append(&body);

    let dialog_ok = dialog.clone();
    entry.connect_activate(move |_| {
        dialog_ok.response(gtk::ResponseType::Ok);
    });

    let ui = ui.clone();
    let state = state.clone();
    dialog.connect_response(move |dialog, response| {
        if response == gtk::ResponseType::Ok {
            let name = entry.text().trim().to_string();
            if !name.is_empty() {
                apply_custom_name(&ui, &state, row.ip, &mac, Some(name));
            }
        }
        dialog.destroy();
    });
    dialog.present();
}

fn setup_shortcuts(ui: &Ui) {
    let controller = gtk::EventControllerKey::new();
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    let window = ui.window.clone();
    let ui = ui.clone();
    controller.connect_key_pressed(move |_, key, _code, state| {
        if !state.contains(gtk::gdk::ModifierType::CONTROL_MASK) {
            return glib::Propagation::Proceed;
        }
        if key == gtk::gdk::Key::c || key == gtk::gdk::Key::C {
            if focus_is_text(&ui.window) {
                return glib::Propagation::Proceed;
            }
            if let Some(row) = selected_row(&ui.selection) {
                copy_text(&ui, &row.ip.to_string());
                return glib::Propagation::Stop;
            }
            return glib::Propagation::Proceed;
        }
        if key == gtk::gdk::Key::_1
            && let Some(row) = selected_row(&ui.selection)
        {
            open_in_browser(&ui, &row);
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    window.add_controller(controller);
}

/// Fills the table with documentation-range hosts for screenshots and UI work.
/// Only compiled into debug builds and only when `NETWORK_SCANNER_DEMO` is set.
#[cfg(debug_assertions)]
fn seed_demo(ui: &Ui, state: &State) {
    let hosts: [(&str, &str, &[u16], f64, &str, &str); 8] = [
        (
            "192.0.2.1",
            "router.lan",
            &[22, 80, 8080],
            1.2,
            "4C:5E:0C:1A:2B:3C",
            "Routerboard.com",
        ),
        (
            "192.0.2.10",
            "nas.local",
            &[22, 80, 443],
            0.8,
            "00:11:32:4D:5E:6F",
            "Synology Incorporated",
        ),
        (
            "192.0.2.12",
            "alpha.lan",
            &[22, 443],
            1.6,
            "2C:CF:67:00:11:22",
            "Raspberry Pi (Trading) Ltd",
        ),
        (
            "192.0.2.14",
            "workstation.lan",
            &[22],
            0.9,
            "3C:22:FB:11:22:33",
            "Apple",
        ),
        (
            "192.0.2.17",
            "camera.lan",
            &[80, 554],
            2.3,
            "24:62:AB:AA:BB:CC",
            "Espressif Inc.",
        ),
        (
            "192.0.2.21",
            "printer.local",
            &[80, 443],
            3.1,
            "3C:2A:F4:12:34:56",
            "Brother Industries",
        ),
        (
            "192.0.2.33",
            "raspberrypi.local",
            &[22],
            4.4,
            "B8:27:EB:00:00:01",
            "Raspberry Pi Foundation",
        ),
        (
            "192.0.2.44",
            "shield.local",
            &[],
            6.2,
            "5A:2B:C2:00:00:01",
            "",
        ),
    ];

    let range = Range::from_network(Ipv4Addr::new(192, 0, 2, 0), 24);
    {
        let mut results = state.results.borrow_mut();
        results.start_scan(range);
        for (ip, hostname, ports, ping, mac, vendor) in hosts {
            let ip: Ipv4Addr = ip.parse().expect("demo address");
            results.host_alive(ip, Some(ping));
            results.set_ports(ip, ports.to_vec());
            results.set_hostname(ip, (!hostname.is_empty()).then(|| hostname.to_owned()));
            results.set_mac(
                ip,
                Some(mac.to_owned()),
                (!vendor.is_empty()).then(|| vendor.to_owned()),
            );
        }
        results.finish_scan(true);
    }
    // Demo a manual name so the bright Name column shows in screenshots.
    state
        .results
        .borrow_mut()
        .set_custom_name(Ipv4Addr::new(192, 0, 2, 10), Some("Office NAS".into()));

    ui.from_entry.set_text("192.0.2.0");
    ui.to_entry.set_text("192.0.2.255");
    ui.mask_dropdown.set_selected(prefix_index(24));
    ui.status.set_text("Finished in 2.4 s");
    ui.progress.set_fraction(1.0);
    ui.counts.set_text("IPs: 256   alive: 8   open: 7");
}
