mod content;
mod fonts;
mod launch;
mod server_picker;
mod storage;

use gtk::glib;
use gtk::prelude::*;
use launch::{Runner, Settings, UpdateState};
use server_picker::ServerPicker;
use std::io::{BufRead, BufReader};
use std::rc::Rc;
use std::time::Duration;

struct ActiveJob {
    child: std::process::Child,
    downloading: bool,
    cancelled: bool,
}

#[derive(Clone)]
struct Fields {
    runner: gtk::DropDown,
    wine: gtk::Entry,
    proton: gtk::Entry,
    gamemode: gtk::CheckButton,
    mangohud: gtk::CheckButton,
    wayland: gtk::CheckButton,
    fps: gtk::SpinButton,
    arizona_root: std::cell::RefCell<String>,
    rodina_root: std::cell::RefCell<String>,
    prefix_override: std::cell::RefCell<String>,
    discord_bridge: gtk::CheckButton,
    auto_cleanup: gtk::CheckButton,
    nickname: gtk::Entry,
    server: Rc<ServerPicker>,
    rodina_server: Rc<ServerPicker>,
    rodina: gtk::ToggleButton,
    arizona_flags: Vec<gtk::CheckButton>,
    rodina_flags: Vec<gtk::CheckButton>,
}

impl Fields {
    fn read(&self) -> Settings {
        Settings {
            runner: if self.runner.selected() == 0 {
                Runner::Proton
            } else {
                Runner::Wine
            },
            wine: self.wine.text().into(),
            proton: self.proton.text().into(),
            gamemode: self.gamemode.is_active(),
            mangohud: self.mangohud.is_active(),
            disable_wayland: !self.wayland.is_active(),
            fps_limit: self.fps.value_as_int() as u32,
            games_root: String::new(),
            arizona_root: self.arizona_root.borrow().clone(),
            rodina_root: self.rodina_root.borrow().clone(),
            prefix_override: self.prefix_override.borrow().clone(),
            discord_bridge: self.discord_bridge.is_active(),
            auto_cleanup: self.auto_cleanup.is_active(),
            nickname: self.nickname.text().into(),
            server: self.server.active_id().unwrap_or_default(),
            rodina_server: self.rodina_server.active_id().unwrap_or_default(),
            rodina: self.rodina.is_active(),
            arizona_flags: selected_flags(&self.arizona_flags),
            rodina_flags: selected_flags(&self.rodina_flags),
        }
    }

    fn set_storage(&self, rodina: bool, path: String) {
        if rodina {
            self.rodina_root.replace(path);
        } else {
            self.arizona_root.replace(path);
        }
    }
}

fn selected_flags(controls: &[gtk::CheckButton]) -> Vec<String> {
    controls
        .iter()
        .zip(launch::GAME_FLAGS)
        .filter_map(|(control, (_, flag))| control.is_active().then(|| flag.to_owned()))
        .collect()
}

fn game_options(
    stack: &gtk::Stack,
    project: &str,
    active: &[String],
    auto_cleanup: Option<&gtk::CheckButton>,
) -> Vec<gtk::CheckButton> {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
    list.add_css_class("game-options");
    let title = if project == "prefix" {
        "Выбери диск или папку для Wine-префикса"
    } else if project == "rodina" {
        "Параметры Родины"
    } else {
        "Параметры Arizona"
    };
    let heading = gtk::Label::new(Some(title));
    heading.add_css_class("heading");
    heading.set_xalign(0.0);
    list.append(&heading);
    let controls = launch::GAME_FLAGS.iter().map(|&(label, flag)| {
        let control = gtk::CheckButton::with_label(label);
        control.set_active(active.iter().any(|value| value == flag));
        if flag == "-trees_new" {
            control.set_tooltip_text(Some("Для новых текстур может потребоваться обновление файлов в официальном лаунчере."));
        }
        list.append(&control);
        control
    }).collect();
    if let Some(auto_cleanup) = auto_cleanup {
        list.append(auto_cleanup);
    }
    stack.add_titled(
        &list,
        Some(project),
        if project == "rodina" {
            "Родина"
        } else {
            "Arizona"
        },
    );
    controls
}

fn add_settings_page(stack: &gtk::Stack, name: &str, title: &str, section: &gtk::Box) {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
    page.add_css_class("settings-content");
    page.append(section);
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&page)
        .build();
    stack.add_titled(&scroll, Some(name), title);
}

fn bind_version(combo: &gtk::ComboBoxText, entry: &gtk::Entry) {
    combo.set_active_id(Some(&entry.text()));
    let selected_path = entry.clone();
    combo.connect_changed(move |combo| {
        if let Some(path) = combo.active_id() {
            if selected_path.text() != path {
                selected_path.set_text(&path);
            }
        }
    });
    let combo = combo.downgrade();
    entry.connect_changed(move |entry| {
        if let Some(combo) = combo.upgrade() {
            if !combo.set_active_id(Some(&entry.text())) {
                combo.set_active(None);
            }
        }
    });
}

fn show_game_state(play: &gtk::Button, status: &gtk::Label, installed: bool, update: UpdateState) {
    let (action, message) = if !installed {
        ("Обновить", "Сборка не скачана")
    } else {
        match update {
            UpdateState::Checking => ("Проверка…", "Проверка обновлений…"),
            UpdateState::Current => ("Играть", "Готов к запуску"),
            UpdateState::Available => ("Обновить", "Требуется обновление"),
            UpdateState::Unavailable => ("Играть", "Проверка обновлений недоступна"),
        }
    };
    play.set_label(action);
    status.set_text(message);
}

fn start_update_checks(settings: &Settings) -> Rc<[std::cell::Cell<UpdateState>; 2]> {
    let checks = Rc::new(std::array::from_fn(|_| {
        std::cell::Cell::new(UpdateState::Unavailable)
    }));
    for (index, (project, flags)) in [
        ("arizona", &settings.arizona_flags),
        ("rodina", &settings.rodina_flags),
    ]
    .into_iter()
    .enumerate()
    {
        let Some(directory) = launch::installed_game(project) else {
            continue;
        };
        checks[index].set(UpdateState::Checking);
        let flags = flags.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(launch::check_update(project, &directory, &flags));
        });
        let checks = Rc::downgrade(&checks);
        glib::timeout_add_local(Duration::from_millis(250), move || {
            let Some(checks) = checks.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let result = match receiver.try_recv() {
                Ok(result) => result,
                Err(std::sync::mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => UpdateState::Unavailable,
            };
            if checks[index].get() == UpdateState::Checking {
                checks[index].set(result);
            }
            glib::ControlFlow::Break
        });
    }
    checks
}

fn settings_row(parent: &gtk::Box, title: &str, control: &impl IsA<gtk::Widget>) {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("settings-row");
    let label = gtk::Label::new(Some(title));
    label.set_xalign(0.0);
    label.set_width_chars(13);
    label.add_css_class("secondary-text");
    control.set_hexpand(true);
    row.append(&label);
    row.append(control);
    parent.append(&row);
}

fn path_row(
    parent: &gtk::Box,
    window: &gtk::Window,
    title: &str,
    value: &str,
    hint: &str,
    action: gtk::FileChooserAction,
) -> gtk::Entry {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let entry = gtk::Entry::new();
    entry.set_hexpand(true);
    entry.set_text(value);
    entry.set_placeholder_text(Some(hint));
    line.append(&entry);

    let choose = gtk::Button::from_icon_name("folder-open-symbolic");
    choose.set_tooltip_text(Some("Выбрать путь"));
    choose.add_css_class("browse-button");
    line.append(&choose);
    settings_row(parent, title, &line);

    let window = window.downgrade();
    let target = entry.clone();
    choose.connect_clicked(move |_| {
        let Some(window) = window.upgrade() else {
            return;
        };
        let dialog = gtk::FileChooserNative::new(
            Some("Выбери путь"),
            Some(&window),
            action,
            Some("Выбрать"),
            Some("Отмена"),
        );
        let target = target.clone();
        glib::MainContext::default().spawn_local(async move {
            if dialog.run_future().await == gtk::ResponseType::Accept {
                if let Some(path) = dialog.file().and_then(|file| file.path()) {
                    target.set_text(&path.to_string_lossy());
                }
            }
        });
    });
    entry
}

fn mount_folders() -> Vec<(String, std::path::PathBuf)> {
    use std::path::PathBuf;

    let mut folders: Vec<_> = gtk::gio::VolumeMonitor::get()
        .mounts()
        .into_iter()
        .filter_map(|mount| Some((mount.name().into(), mount.root().path()?)))
        .collect();
    if let Ok(mountinfo) = std::fs::read_to_string("/proc/self/mountinfo") {
        for line in mountinfo.lines() {
            let Some((mount, filesystem)) = line.split_once(" - ") else {
                continue;
            };
            let Some(target) = mount.split_whitespace().nth(4) else {
                continue;
            };
            let source = filesystem.split_whitespace().nth(1).unwrap_or_default();
            let target = PathBuf::from(target.replace("\\040", " ").replace("\\134", "\\"));
            let removable = ["/run/media", "/media", "/mnt"]
                .iter()
                .any(|base| target.starts_with(base));
            let extra_disk = source.starts_with("/dev/")
                && target
                    .parent()
                    .is_some_and(|parent| parent == std::path::Path::new("/"))
                && ![
                    "/home", "/root", "/boot", "/efi", "/var", "/srv", "/opt", "/usr", "/tmp",
                ]
                .iter()
                .any(|system| target == std::path::Path::new(system));
            if (removable || extra_disk) && !folders.iter().any(|(_, path)| *path == target) {
                if let Some(name) = target.file_name() {
                    folders.push((name.to_string_lossy().into_owned(), target));
                }
            }
        }
    }
    folders.retain(|(_, path)| path.is_absolute() && path.is_dir());
    folders.sort_by(|(_, a), (_, b)| a.cmp(b));
    folders.dedup_by(|(_, a), (_, b)| a == b);
    folders
}

async fn choose_storage_folder(
    window: &gtk::Window,
    settings: &Settings,
    project: &str,
    accept: &str,
) -> Option<std::path::PathBuf> {
    let title = match project {
        "prefix" => "Выбор диска для переноса",
        "rodina" => "Установка Родины",
        _ => "Установка Arizona",
    };
    let custom = gtk::ResponseType::Other(1);
    let dialog = gtk::Dialog::builder()
        .title(title)
        .transient_for(window)
        .modal(true)
        .use_header_bar(0)
        .default_width(550)
        .build();
    dialog.add_css_class("app-shell");
    dialog.add_css_class("storage-dialog");
    set_project_theme(
        &dialog,
        project == "rodina" || (project == "prefix" && settings.rodina),
    );

    dialog.add_button("Отмена", gtk::ResponseType::Cancel);
    dialog.add_button("Другая папка…", custom);
    let confirm = dialog.add_button(accept, gtk::ResponseType::Accept);
    confirm.add_css_class("suggested-action");
    dialog.set_default_response(gtk::ResponseType::Accept);
    dialog.set_response_sensitive(gtk::ResponseType::Accept, false);

    let content = dialog.content_area();
    content.add_css_class("storage-content");
    content.set_spacing(12);
    let heading = gtk::Label::new(Some("Диски и папки"));
    heading.set_xalign(0.0);
    heading.add_css_class("heading");
    content.append(&heading);
    let list = gtk::ListBox::new();
    list.add_css_class("storage-list");
    list.set_selection_mode(gtk::SelectionMode::Single);
    list.set_activate_on_single_click(false);
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .min_content_height(205)
        .max_content_height(348)
        .propagate_natural_height(true)
        .vexpand(true)
        .child(&list)
        .build();
    content.append(&scroll);

    let mounts = mount_folders();
    let mut destinations = Vec::new();
    let prefix = settings.prefix_directory();
    let game_directory = settings.game_directory(project);
    let directory = if project == "prefix" || game_directory.starts_with(&prefix) {
        prefix
    } else {
        game_directory
    };
    if let Some(folder) = directory.parent().filter(|path| path.is_dir()) {
        if folder != glib::home_dir() && !mounts.iter().any(|(_, path)| path == folder) {
            destinations.push(("Текущая папка".to_owned(), folder.to_path_buf()));
        }
    }
    destinations.push(("Домашняя папка".to_owned(), glib::home_dir()));
    destinations.extend(
        mounts
            .into_iter()
            .filter(|(_, path)| *path != glib::home_dir()),
    );

    for (name, path) in &destinations {
        let file = gtk::gio::File::for_path(path);
        let info = file
            .query_filesystem_info(
                "filesystem::size,filesystem::free",
                gtk::gio::Cancellable::NONE,
            )
            .ok();
        let writable = file
            .query_info(
                "access::can-write",
                gtk::gio::FileQueryInfoFlags::NONE,
                gtk::gio::Cancellable::NONE,
            )
            .is_ok_and(|info| info.boolean("access::can-write"));
        let row = gtk::ListBoxRow::new();
        row.set_selectable(writable);
        row.set_activatable(writable);
        let body = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        body.add_css_class("storage-row");
        let icon = gtk::Image::from_icon_name("drive-harddisk-symbolic");
        icon.set_pixel_size(26);
        body.append(&icon);
        let details = gtk::Box::new(gtk::Orientation::Vertical, 4);
        details.set_hexpand(true);
        let label = gtk::Label::new(Some(name));
        label.add_css_class("storage-name");
        label.set_xalign(0.0);
        details.append(&label);
        let path_label = gtk::Label::new(Some(&path.to_string_lossy()));
        path_label.set_xalign(0.0);
        path_label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        path_label.set_tooltip_text(Some(&path.to_string_lossy()));
        path_label.add_css_class("secondary-text");
        details.append(&path_label);

        let space = info
            .filter(|info| info.has_attribute("filesystem::free"))
            .map(|info| {
                let total = info.attribute_uint64("filesystem::size");
                let free = info.attribute_uint64("filesystem::free");
                if total > 0 {
                    let usage = gtk::ProgressBar::new();
                    usage.set_fraction(total.saturating_sub(free) as f64 / total as f64);
                    details.append(&usage);
                    format!(
                        "Свободно {} из {}",
                        glib::format_size(free),
                        glib::format_size(total)
                    )
                } else {
                    format!("Свободно {}", glib::format_size(free))
                }
            });
        let caption = if writable {
            space.as_deref().unwrap_or("Свободное место неизвестно")
        } else {
            "Нет доступа на запись"
        };
        let space_label = gtk::Label::new(Some(caption));
        space_label.set_xalign(0.0);
        space_label.add_css_class("secondary-text");
        details.append(&space_label);
        body.append(&details);
        row.set_child(Some(&body));
        list.append(&row);
        if writable && list.selected_row().is_none() {
            list.select_row(Some(&row));
            dialog.set_response_sensitive(gtk::ResponseType::Accept, true);
        }
    }
    list.connect_row_selected({
        let dialog = dialog.downgrade();
        move |_, row| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.set_response_sensitive(gtk::ResponseType::Accept, row.is_some());
            }
        }
    });
    list.connect_row_activated({
        let dialog = dialog.downgrade();
        move |_, _| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.response(gtk::ResponseType::Accept);
            }
        }
    });
    let response = dialog.run_future().await;
    let selected = list
        .selected_row()
        .and_then(|row| destinations.get(row.index() as usize))
        .map(|(_, path)| path.clone());
    dialog.close();
    if response == gtk::ResponseType::Accept {
        return selected;
    }
    if response != custom {
        return None;
    }
    let chooser = gtk::FileChooserNative::new(
        Some("Выбери папку"),
        Some(window),
        gtk::FileChooserAction::SelectFolder,
        Some(accept),
        Some("Отмена"),
    );
    for (_, folder) in &destinations {
        let _ = chooser.add_shortcut_folder(&gtk::gio::File::for_path(folder));
    }
    if let Some(path) = selected {
        let _ = chooser.set_current_folder(Some(&gtk::gio::File::for_path(path)));
    }
    if chooser.run_future().await == gtk::ResponseType::Accept {
        chooser
            .file()
            .and_then(|file| file.path())
            .filter(|path| path.is_dir())
    } else {
        None
    }
}

fn open_path(path: &std::path::Path, status: &gtk::Label) {
    if !path.exists() {
        status.set_text(&format!("Путь пока недоступен: {}", path.display()));
        return;
    }
    let uri = gtk::gio::File::for_path(path).uri();
    if let Err(error) =
        gtk::gio::AppInfo::launch_default_for_uri(&uri, None::<&gtk::gio::AppLaunchContext>)
    {
        status.set_text(&format!("Не удалось открыть: {error}"));
    }
}

fn build_menu(
    button: &gtk::MenuButton,
    window: &gtk::ApplicationWindow,
    status: &gtk::Label,
    fields: &Rc<Fields>,
    refresh_theme: impl Fn() + Clone + 'static,
) {
    let menu = gtk::Popover::new();
    let items = gtk::Box::new(gtk::Orientation::Vertical, 2);
    items.add_css_class("menu-items");
    let entries = [
        "Папка игры",
        "Файл настроек",
        "Журнал запуска",
        "Импортировать официальную тему",
        "О программе",
    ];
    for (index, label) in entries.into_iter().enumerate() {
        let item = gtk::Button::with_label(label);
        item.add_css_class("flat");
        if let Some(label) = item.child().and_downcast::<gtk::Label>() {
            label.set_xalign(0.0);
        }
        let menu = menu.downgrade();
        let window = window.downgrade();
        let status = status.clone();
        let fields = fields.clone();
        let refresh_theme = refresh_theme.clone();
        item.connect_clicked(move |_| {
            if let Some(menu) = menu.upgrade() {
                menu.popdown();
            }
            match index {
                0 => {
                    let project = if fields.rodina.is_active() {
                        "rodina"
                    } else {
                        "arizona"
                    };
                    if let Some(directory) = launch::installed_game(project) {
                        open_path(&directory, &status);
                    } else {
                        status.set_text("Сборка не скачана");
                    }
                }
                1 => open_path(&launch::config_path(), &status),
                2 => open_path(&launch::log_path(), &status),
                3 => {
                    let Some(window) = window.upgrade() else {
                        return;
                    };
                    let status = status.clone();
                    let refresh_theme = refresh_theme.clone();
                    glib::MainContext::default().spawn_local(async move {
                        let dialog = gtk::FileChooserDialog::new(
                            Some("Выбери папку theme-assets оригинального лаунчера"),
                            Some(&window),
                            gtk::FileChooserAction::SelectFolder,
                            &[
                                ("Отмена", gtk::ResponseType::Cancel),
                                ("Импортировать", gtk::ResponseType::Accept),
                            ],
                        );
                        dialog.set_modal(true);
                        let accepted = dialog.run_future().await == gtk::ResponseType::Accept;
                        let source = dialog.file().and_then(|file| file.path());
                        dialog.close();
                        if let Some(source) = source.filter(|_| accepted) {
                            let imported = std::process::Command::new("python3")
                                .args(["-I", "-c", include_str!("../vendor/official-art.py")])
                                .arg(launch::winello_config_path())
                                .arg("arizona")
                                .arg(Settings::load().unwrap_or_default().prefix_directory())
                                .arg(launch::config_path().with_file_name("official-theme"))
                                .arg(source)
                                .status()
                                .is_ok_and(|status| status.success());
                            if imported {
                                refresh_theme();
                                status.set_text("Официальная тема импортирована.");
                            } else {
                                status.set_text("В выбранной папке нет файлов официальной темы.");
                            }
                        }
                    });
                }
                _ => {
                    if let Some(window) = window.upgrade() {
                        let about = gtk::AboutDialog::builder()
                            .transient_for(&window)
                            .modal(true)
                            .title("О программе")
                            .program_name("AGL Rust")
                            .version(env!("CARGO_PKG_VERSION"))
                            .comments("Независимый неофициальный лаунчер Arizona RP и Родины для Linux.")
                            .copyright("Права на названия, значки и игровые материалы принадлежат их правообладателям.")
                            .build();
                        let logo = project_logo(fields.rodina.is_active());
                        about.set_logo(logo.as_ref());
                        about.add_credit_section(
                            "Вопросы об использовании материалов",
                            &[
                                "Почта <playgadgetnik@inbox.ru>",
                                "Почта <playgadgetnik@gmail.com>",
                                "Telegram @GADGETNiK https://t.me/GADGETNiK",
                            ],
                        );
                        about.present();
                    }
                }
            }
        });
        items.append(&item);
    }
    menu.set_child(Some(&items));
    button.set_popover(Some(&menu));
}

fn format_online(value: &str) -> String {
    let count = value.len();
    let mut formatted = String::new();
    for (index, digit) in value.chars().enumerate() {
        if index != 0 && (count - index) % 3 == 0 {
            formatted.push(' ');
        }
        formatted.push(digit);
    }
    formatted
}

type ServerViews = Vec<(
    String,
    std::rc::Weak<ServerPicker>,
    glib::WeakRef<gtk::Label>,
)>;

fn show_server_feed(views: &ServerViews, data: &str) {
    for (project, combo, total) in views {
        let (Some(combo), Some(total)) = (combo.upgrade(), total.upgrade()) else {
            continue;
        };
        let mut rows = String::new();
        let mut current_total = None;
        for line in data.lines() {
            let Some((group, entry)) = line.split_once('\t') else {
                continue;
            };
            if group != project {
                continue;
            }
            if let Some(server) = entry.strip_prefix("server\t") {
                rows.push_str(server);
                rows.push('\n');
            } else if let Some((players, queue)) = entry
                .strip_prefix("total\t")
                .and_then(|entry| entry.split_once('\t'))
            {
                current_total = Some(if queue == "0" {
                    format_online(players)
                } else {
                    format!("{} (+{})", format_online(players), format_online(queue))
                });
            }
        }
        total.set_text(current_total.as_deref().unwrap_or("Нет данных"));
        if rows.is_empty() {
            let fallback = if project == "rodina" {
                include_str!("../vendor/rodina-servers.tsv")
            } else {
                include_str!("../vendor/arizona-servers.tsv")
            };
            for (name, address) in fallback.lines().filter_map(|line| line.split_once('\t')) {
                rows.push_str(&format!("{name} · Нет данных\t{address}\n"));
            }
        }
        combo.fill(&rows);
    }
}

fn refresh_servers(views: &[(&str, &Rc<ServerPicker>, &gtk::Label)]) {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = std::process::Command::new("python3")
            .args([
                "-I",
                "-c",
                concat!(
                    include_str!("../vendor/image-cache.py"),
                    "\n",
                    include_str!("../vendor/official-servers.py")
                ),
            ])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn();
        let Ok(mut process) = result else { return };
        if let Some(output) = process.stdout.take() {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { break };
                if sender.send(line).is_err() {
                    let _ = process.kill();
                    break;
                }
            }
        }
        let _ = process.wait();
    });
    let views: ServerViews = views
        .iter()
        .map(|(project, combo, total)| {
            (project.to_string(), Rc::downgrade(combo), total.downgrade())
        })
        .collect();
    let mut feed = String::new();
    let mut displayed = false;
    glib::timeout_add_local(Duration::from_millis(150), move || {
        if views.iter().all(|(_, combo, _)| combo.upgrade().is_none()) {
            return glib::ControlFlow::Break;
        }
        for _ in 0..96 {
            let line = match receiver.try_recv() {
                Ok(line) => line,
                Err(std::sync::mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if !displayed {
                        show_server_feed(&views, "");
                    }
                    return glib::ControlFlow::Break;
                }
            };
            if line == "feed-ready" {
                show_server_feed(&views, &feed);
                displayed = true;
            } else if !displayed {
                feed.push_str(&line);
                feed.push('\n');
            } else if let Some((project, entry)) = line.split_once('\t') {
                if let Some((address, path)) = entry
                    .strip_prefix("icon\t")
                    .and_then(|entry| entry.split_once('\t'))
                {
                    if let Some(combo) = views
                        .iter()
                        .find(|(name, _, _)| name == project)
                        .and_then(|(_, combo, _)| combo.upgrade())
                    {
                        combo.set_icon(address, path);
                    }
                }
            }
        }
        glib::ControlFlow::Continue
    });
}

const ARIZONA_ICON: &[u8] =
    include_bytes!("../packaging/io.github.gadgetn1k.ArizonaLinuxLauncher.png");
const RODINA_ICON: &[u8] = include_bytes!("../packaging/rodina.png");

fn project_logo_path(is_rodina: bool) -> std::path::PathBuf {
    glib::user_data_dir()
        .join("icons/hicolor/256x256/apps")
        .join(if is_rodina {
            "io.github.gadgetn1k.ArizonaLinuxLauncher.rodina.png"
        } else {
            "io.github.gadgetn1k.ArizonaLinuxLauncher.png"
        })
}

fn install_project_icons() -> Result<(), Box<dyn std::error::Error>> {
    for (is_rodina, bytes) in [(false, ARIZONA_ICON), (true, RODINA_ICON)] {
        let path = project_logo_path(is_rodina);
        if std::fs::read(&path)
            .as_deref()
            .is_ok_and(|current| current == bytes)
        {
            continue;
        }
        if let Some(directory) = path.parent() {
            std::fs::create_dir_all(directory)?;
        }
        glib::file_set_contents(&path, bytes)?;
    }
    Ok(())
}

fn project_logo(is_rodina: bool) -> Option<gtk::gdk::Texture> {
    let bytes = if is_rodina { RODINA_ICON } else { ARIZONA_ICON };
    gtk::gdk::Texture::from_bytes(&glib::Bytes::from_static(bytes)).ok()
}

fn update_plasma_icon(is_rodina: bool) -> Result<(), Box<dyn std::error::Error>> {
    if !std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| {
        desktop
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("KDE"))
    }) {
        return Ok(());
    }

    const DESKTOP_ID: &str = "io.github.gadgetn1k.ArizonaLinuxLauncher.desktop";
    const GROUP: &str = "Desktop Entry";
    const DEFAULT_ICON: &str = "io.github.gadgetn1k.ArizonaLinuxLauncher";
    let icon_path = project_logo_path(is_rodina);
    let icon = match icon_path.to_str().filter(|_| icon_path.is_file()) {
        Some(path) => path,
        None if is_rodina => return Ok(()),
        None => DEFAULT_ICON,
    };

    let applications = glib::user_data_dir().join("applications");
    let target = applications.join(DESKTOP_ID);
    let source = if target.is_file() {
        target.clone()
    } else if let Some(path) =
        gtk::gio::DesktopAppInfo::new(DESKTOP_ID).and_then(|entry| entry.filename())
    {
        path
    } else {
        return Ok(());
    };
    let entry = glib::KeyFile::new();
    entry.load_from_file(
        source,
        glib::KeyFileFlags::KEEP_COMMENTS | glib::KeyFileFlags::KEEP_TRANSLATIONS,
    )?;
    if entry.string(GROUP, "Icon").is_ok_and(|value| value == icon) {
        return Ok(());
    }
    entry.set_string(GROUP, "Icon", icon);
    std::fs::create_dir_all(&applications)?;
    glib::file_set_contents(&target, entry.to_data().as_bytes())?;
    Ok(())
}

fn update_window_icon(window: &gtk::ApplicationWindow, is_rodina: bool) {
    if let Some(toplevel) = window
        .surface()
        .and_then(|surface| surface.downcast::<gtk::gdk::Toplevel>().ok())
    {
        let logo = project_logo(is_rodina);
        toplevel.set_icon_list(logo.as_slice());
    }
    if let Err(error) = update_plasma_icon(is_rodina) {
        eprintln!("Не удалось обновить значок AGL Rust в Plasma: {error}");
    }
}

fn official_art(project: &str) -> Option<[gtk::gdk::Texture; 2]> {
    read_art(&official_art_bytes(project, false)?)
}

fn official_art_bytes(project: &str, download: bool) -> Option<Vec<u8>> {
    let mut command = std::process::Command::new("python3");
    command
        .args(["-I", "-c", include_str!("../vendor/official-art.py")])
        .arg(launch::winello_config_path())
        .arg(project)
        .arg(Settings::load().unwrap_or_default().prefix_directory())
        .arg(launch::config_path().with_file_name("official-theme"));
    if download {
        command.arg("--download");
    }
    let output = command.output().ok()?;
    output.status.success().then_some(output.stdout)
}

fn read_art(bytes: &[u8]) -> Option<[gtk::gdk::Texture; 2]> {
    let mut remaining = bytes;
    let mut read_texture = || {
        let size = u32::from_le_bytes(remaining.get(..4)?.try_into().ok()?) as usize;
        let bytes = remaining.get(4..4 + size)?.to_vec();
        remaining = remaining.get(4 + size..)?;
        gtk::gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes)).ok()
    };
    Some([read_texture()?, read_texture()?])
}

fn set_project_theme(window: &impl IsA<gtk::Widget>, rodina: bool) {
    if rodina {
        window.add_css_class("rodina-theme");
    } else {
        window.remove_css_class("rodina-theme");
    }
}

fn dialog_header(window: &gtk::Window, close_label: &str) -> gtk::HeaderBar {
    let header = gtk::HeaderBar::new();
    header.set_show_title_buttons(false);
    let close = gtk::Button::from_icon_name("window-close-symbolic");
    close.set_tooltip_text(Some(close_label));
    close.add_css_class("close-window");
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    actions.add_css_class("window-actions");
    actions.append(&close);
    header.pack_end(&actions);
    let window = window.downgrade();
    close.connect_clicked(move |_| {
        if let Some(window) = window.upgrade() {
            window.close();
        }
    });
    header
}

fn window_controls(window: &gtk::ApplicationWindow) -> gtk::Box {
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    for (icon, label, action) in [
        ("window-minimize-symbolic", "Свернуть", 0),
        ("window-maximize-symbolic", "Развернуть", 1),
        ("window-close-symbolic", "Закрыть", 2),
    ] {
        let button = gtk::Button::from_icon_name(icon);
        button.set_tooltip_text(Some(label));
        let target = window.downgrade();
        button.connect_clicked(move |_| {
            let Some(window) = target.upgrade() else {
                return;
            };
            match action {
                0 => window.minimize(),
                1 if window.is_maximized() => window.unmaximize(),
                1 => window.maximize(),
                _ => window.close(),
            }
        });
        if action == 1 {
            let button = button.downgrade();
            window.connect_maximized_notify(move |window| {
                if let Some(button) = button.upgrade() {
                    let maximized = window.is_maximized();
                    button.set_icon_name(if maximized {
                        "window-restore-symbolic"
                    } else {
                        "window-maximize-symbolic"
                    });
                    button.set_tooltip_text(Some(if maximized {
                        "Восстановить"
                    } else {
                        "Развернуть"
                    }));
                }
            });
        }
        if action == 2 {
            button.add_css_class("close-window");
        }
        controls.append(&button);
    }
    controls
}

fn adapt_main_layout(window: &gtk::ApplicationWindow, footer: &gtk::Box) {
    let footer = footer.downgrade();
    window.connect_realize(move |window| {
        let Some(surface) = window.surface() else {
            return;
        };
        let window = window.downgrade();
        let footer = footer.clone();
        surface.connect_layout(move |_, width, height| {
            let (Some(window), Some(footer)) = (window.upgrade(), footer.upgrade()) else {
                return;
            };
            let narrow = width < 760;
            let short = height < 590;
            let wide = width >= 1500 && height >= 740;
            for (class, enabled) in [("narrow", narrow), ("short", short), ("wide", wide)] {
                if enabled && !window.has_css_class(class) {
                    window.add_css_class(class);
                } else if !enabled && window.has_css_class(class) {
                    window.remove_css_class(class);
                }
            }
            footer.set_orientation(if narrow {
                gtk::Orientation::Vertical
            } else {
                gtk::Orientation::Horizontal
            });
        });
    });
}

fn build_ui(app: &gtk::Application) {
    if let Some(window) = app.active_window() {
        window.present();
        return;
    }
    let (settings, startup_status) = match Settings::load() {
        Ok(settings) => (settings, String::new()),
        Err(error) => (
            Settings::default(),
            format!("Ошибка чтения настроек: {error}"),
        ),
    };
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Arizona для Linux")
        .default_width(1120)
        .default_height(660)
        .build();
    window.set_icon_name(Some("io.github.gadgetn1k.ArizonaLinuxLauncher"));
    window.add_css_class("app-shell");
    window.add_css_class("main-shell");

    let header = gtk::HeaderBar::new();
    header.set_show_title_buttons(false);
    header.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
    let project_controls = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    project_controls.set_valign(gtk::Align::Center);
    let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    tabs.add_css_class("project-tabs");
    let arizona = gtk::ToggleButton::with_label("Arizona");
    let rodina = gtk::ToggleButton::with_label("Родина");
    rodina.set_group(Some(&arizona));
    if settings.rodina {
        rodina.set_active(true);
    } else {
        arizona.set_active(true);
    }
    tabs.append(&arizona);
    tabs.append(&rodina);
    project_controls.append(&tabs);
    header.pack_start(&project_controls);
    let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 3);
    toolbar.add_css_class("window-actions");
    let settings_button = gtk::Button::from_icon_name("emblem-system-symbolic");
    settings_button.set_tooltip_text(Some("Настройки запуска"));
    let menu_button = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text("Меню лаунчера")
        .build();
    toolbar.append(&settings_button);
    toolbar.append(&menu_button);
    let separator = gtk::Separator::new(gtk::Orientation::Vertical);
    separator.set_valign(gtk::Align::Center);
    toolbar.append(&separator);
    toolbar.append(&window_controls(&window));
    header.pack_end(&toolbar);
    window.set_titlebar(Some(&header));

    let backdrop = gtk::Overlay::new();
    let artwork = gtk::Picture::new();
    artwork.set_content_fit(gtk::ContentFit::Cover);
    backdrop.set_child(Some(&artwork));
    let foreground = gtk::Picture::new();
    foreground.set_content_fit(gtk::ContentFit::Cover);
    backdrop.add_overlay(&foreground);
    let stage = gtk::Box::new(gtk::Orientation::Vertical, 24);
    stage.add_css_class("stage");

    let game = gtk::Box::new(gtk::Orientation::Vertical, 6);
    game.set_valign(gtk::Align::Start);
    game.add_css_class("game-overview");
    game.set_halign(gtk::Align::Start);
    let brand = gtk::Label::new(Some("ARIZONA"));
    brand.add_css_class("game-title");
    brand.set_xalign(0.0);
    game.append(&brand);

    let nickname = gtk::Entry::new();
    nickname.add_css_class("nickname");
    nickname.set_placeholder_text(Some("Игровой ник"));
    nickname.set_text(&settings.nickname);
    nickname.set_width_chars(16);
    nickname.set_icon_from_icon_name(
        gtk::EntryIconPosition::Primary,
        Some("avatar-default-symbolic"),
    );
    nickname.set_tooltip_text(Some("Игровой ник"));
    project_controls.append(&nickname);

    let servers = gtk::Stack::new();
    servers.add_css_class("connection");
    let server = ServerPicker::new(&settings.server, "Сервер Arizona RP");
    server.fill(include_str!("../vendor/arizona-servers.tsv"));
    servers.add_named(server.widget(), Some("arizona"));
    let rodina_server = ServerPicker::new(&settings.rodina_server, "Сервер Родины RP");
    rodina_server.fill(include_str!("../vendor/rodina-servers.tsv"));
    servers.add_named(rodina_server.widget(), Some("rodina"));

    let online_title = gtk::Label::new(Some("Общий онлайн"));
    online_title.add_css_class("secondary-text");
    online_title.set_xalign(0.0);
    online_title.set_margin_top(12);
    game.append(&online_title);
    let online = gtk::Stack::new();
    let arizona_online = gtk::Label::new(Some("Загрузка…"));
    let rodina_online = gtk::Label::new(Some("Загрузка…"));
    for (project, count) in [("arizona", &arizona_online), ("rodina", &rodina_online)] {
        count.set_xalign(0.0);
        count.add_css_class("online-count");
        online.add_named(count, Some(project));
    }
    game.append(&online);
    refresh_servers(&[
        ("arizona", &server, &arizona_online),
        ("rodina", &rodina_server, &rodina_online),
    ]);
    let server_ref = Rc::downgrade(&server);
    let rodina_server_ref = Rc::downgrade(&rodina_server);
    let arizona_online = arizona_online.downgrade();
    let rodina_online = rodina_online.downgrade();
    glib::timeout_add_seconds_local(30, move || {
        let (Some(server), Some(rodina_server), Some(arizona_online), Some(rodina_online)) = (
            server_ref.upgrade(),
            rodina_server_ref.upgrade(),
            arizona_online.upgrade(),
            rodina_online.upgrade(),
        ) else {
            return glib::ControlFlow::Break;
        };
        refresh_servers(&[
            ("arizona", &server, &arizona_online),
            ("rodina", &rodina_server, &rodina_online),
        ]);
        glib::ControlFlow::Continue
    });

    let resources = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    resources.add_css_class("resource-actions");
    resources.set_margin_top(12);
    let links = [
        ("Сайт", "https://arizona-rp.com/", "https://rodina-rp.com/"),
        (
            "Форум",
            "https://forum.arizona-rp.com/",
            "https://forum.rodina-rp.com/",
        ),
        (
            "База знаний",
            "https://chatwoot.arizona-rp.com/hc/arizona-rp/ru",
            "https://help.rodina-rp.com/",
        ),
    ]
    .map(|(label, arizona_url, rodina_url)| {
        let link = gtk::LinkButton::with_label(arizona_url, label);
        resources.append(&link);
        (link, arizona_url, rodina_url)
    });
    game.append(&resources);

    let news_heading = gtk::Label::new(Some("Обновления"));
    news_heading.set_xalign(0.0);
    news_heading.set_margin_top(16);
    news_heading.add_css_class("news-heading");
    game.append(&news_heading);
    let news = content::news();
    game.append(&news);

    let mods = gtk::Button::with_label("Модификации");
    resources.append(&mods);
    let refresh_mods = |button: &gtk::Button, is_rodina| {
        let project = if is_rodina { "rodina" } else { "arizona" };
        let available = launch::installed_game(project).is_some();
        button.set_sensitive(available);
        button.set_tooltip_text((!available).then_some("Сначала установи сборку выбранной игры"));
    };
    mods.connect_clicked({
        let window = window.downgrade();
        let rodina = rodina.downgrade();
        move |_| {
            if let (Some(window), Some(rodina)) = (window.upgrade(), rodina.upgrade()) {
                content::show_mods(
                    &window,
                    if rodina.is_active() {
                        "rodina"
                    } else {
                        "arizona"
                    },
                );
            }
        }
    });
    let poll_mods = mods.downgrade();
    let poll_tab = rodina.downgrade();
    glib::timeout_add_local(Duration::from_secs(2), move || {
        let (Some(mods), Some(rodina)) = (poll_mods.upgrade(), poll_tab.upgrade()) else {
            return glib::ControlFlow::Break;
        };
        refresh_mods(&mods, rodina.is_active());
        glib::ControlFlow::Continue
    });

    let refresh_themes = {
        let rodina = rodina.downgrade();
        let artwork = artwork.downgrade();
        let foreground = foreground.downgrade();
        move || {
            if rodina.upgrade().is_none() {
                return glib::ControlFlow::Break;
            }
            for project in ["arizona", "rodina"] {
                let (sender, receiver) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let _ = sender.send(official_art_bytes(project, true).is_some());
                });
                let rodina = rodina.clone();
                let artwork = artwork.clone();
                let foreground = foreground.clone();
                glib::timeout_add_local(Duration::from_millis(250), move || {
                    let (Some(rodina), Some(artwork), Some(foreground)) =
                        (rodina.upgrade(), artwork.upgrade(), foreground.upgrade())
                    else {
                        return glib::ControlFlow::Break;
                    };
                    match receiver.try_recv() {
                        Ok(true) if rodina.is_active() == (project == "rodina") => {
                            if let Some([background, characters]) = official_art(project) {
                                artwork.set_paintable(Some(&background));
                                foreground.set_paintable(Some(&characters));
                            }
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            return glib::ControlFlow::Continue
                        }
                        _ => {}
                    }
                    glib::ControlFlow::Break
                });
            }
            glib::ControlFlow::Continue
        }
    };
    refresh_themes();
    glib::timeout_add_seconds_local(30 * 60, refresh_themes);

    let update_project = {
        let servers = servers.clone();
        let window = window.downgrade();
        move |tab: &gtk::ToggleButton| {
            let is_rodina = tab.is_active();
            if let Some(window) = window.upgrade() {
                set_project_theme(&window, is_rodina);
                update_window_icon(&window, is_rodina);
            }
            let project = if is_rodina { "rodina" } else { "arizona" };
            servers.set_visible_child_name(project);
            online.set_visible_child_name(project);
            brand.set_text(if is_rodina { "РОДИНА" } else { "ARIZONA" });
            news.set_visible_child_name(project);
            refresh_mods(&mods, is_rodina);
            for (link, arizona_url, rodina_url) in &links {
                link.set_uri(if is_rodina { rodina_url } else { arizona_url });
            }
            if let Some([background, characters]) = official_art(project) {
                artwork.set_paintable(Some(&background));
                foreground.set_paintable(Some(&characters));
            } else {
                artwork.set_paintable(None::<&gtk::gdk::Texture>);
                foreground.set_paintable(None::<&gtk::gdk::Texture>);
            }
        }
    };
    update_project(&rodina);
    rodina.connect_toggled(update_project.clone());
    window.connect_map({
        let rodina = rodina.downgrade();
        move |window| {
            if let Some(rodina) = rodina.upgrade() {
                update_window_icon(window, rodina.is_active());
            }
        }
    });
    stage.append(&game);
    let spacer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    spacer.set_vexpand(true);
    stage.append(&spacer);

    let footer = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    footer.add_css_class("launch-bar");
    let activity = gtk::Box::new(gtk::Orientation::Vertical, 7);
    activity.set_hexpand(true);
    activity.set_valign(gtk::Align::Center);
    let status = gtk::Label::new(Some(if startup_status.is_empty() {
        "Готов к запуску"
    } else {
        &startup_status
    }));
    status.set_wrap(true);
    status.set_xalign(0.0);
    status.set_selectable(true);
    status.add_css_class("launch-status");
    activity.append(&status);
    let progress_bar = gtk::ProgressBar::new();
    progress_bar.set_visible(false);
    activity.append(&progress_bar);
    footer.append(&activity);

    let launch_actions = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    launch_actions.add_css_class("launch-actions");
    launch_actions.set_hexpand(false);
    launch_actions.set_halign(gtk::Align::End);
    servers.set_hexpand(false);
    launch_actions.append(&servers);
    let play = gtk::Button::with_label("Играть");
    play.add_css_class("play");
    launch_actions.append(&play);
    footer.append(&launch_actions);
    adapt_main_layout(&window, &footer);
    stage.append(&footer);
    backdrop.add_overlay(&stage);
    backdrop.set_measure_overlay(&stage, true);
    window.set_child(Some(&backdrop));

    let preferences = gtk::Window::builder()
        .title("Настройки запуска")
        .transient_for(&window)
        .destroy_with_parent(true)
        .hide_on_close(true)
        .default_width(730)
        .default_height(445)
        .build();
    preferences.add_css_class("app-shell");
    set_project_theme(&preferences, rodina.is_active());
    let settings_theme = preferences.downgrade();
    rodina.connect_toggled(move |tab| {
        if let Some(preferences) = settings_theme.upgrade() {
            set_project_theme(&preferences, tab.is_active());
        }
    });
    preferences.set_titlebar(Some(&dialog_header(&preferences, "Закрыть настройки")));
    settings_button.connect_clicked({
        let preferences = preferences.clone();
        move |_| preferences.present()
    });

    let settings_layout = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let settings_pages = gtk::Stack::new();
    settings_pages.set_vexpand(true);
    let navigation = gtk::StackSwitcher::new();
    navigation.set_stack(Some(&settings_pages));
    navigation.add_css_class("project-tabs");
    navigation.add_css_class("dialog-tabs");
    settings_layout.append(&navigation);
    settings_layout.append(&settings_pages);
    preferences.set_child(Some(&settings_layout));
    let controls = gtk::Box::new(gtk::Orientation::Vertical, 10);
    controls.add_css_class("settings-card");
    let runner_page = gtk::Box::new(gtk::Orientation::Vertical, 12);
    runner_page.append(&controls);
    add_settings_page(&settings_pages, "runner", "Запуск", &runner_page);
    let heading = gtk::Label::new(Some("Среда запуска"));
    heading.add_css_class("heading");
    heading.set_xalign(0.0);
    controls.append(&heading);
    let runner = gtk::DropDown::from_strings(&["Proton через umu", "Wine"]);
    runner.set_selected(if settings.runner == Runner::Proton {
        0
    } else {
        1
    });
    settings_row(&controls, "Раннер", &runner);

    let file = gtk::FileChooserAction::Open;
    let folder = gtk::FileChooserAction::SelectFolder;
    let proton_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let proton_versions = gtk::ComboBoxText::new();
    proton_versions.append(Some(""), "Автовыбор Proton");
    proton_versions.append(Some("GE-Proton"), "GE-Proton · скачать через umu");
    for path in launch::local_versions(true) {
        if let Some(name) = path.file_name() {
            proton_versions.append(Some(&path.to_string_lossy()), &name.to_string_lossy());
        }
    }
    settings_row(&proton_box, "Версия", &proton_versions);
    let proton = path_row(
        &proton_box,
        &preferences,
        "Папка",
        &settings.proton,
        "Пусто — автовыбор Proton",
        folder,
    );
    bind_version(&proton_versions, &proton);
    controls.append(&proton_box);

    let wine_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let wine_versions = gtk::ComboBoxText::new();
    wine_versions.append(Some(""), "Системный Wine");
    for path in launch::local_versions(false) {
        if let Some(name) = path
            .parent()
            .and_then(std::path::Path::parent)
            .and_then(std::path::Path::file_name)
        {
            wine_versions.append(Some(&path.to_string_lossy()), &name.to_string_lossy());
        }
    }
    settings_row(&wine_box, "Версия", &wine_versions);
    let wine = path_row(
        &wine_box,
        &preferences,
        "Файл Wine",
        &settings.wine,
        "Пусто — системный Wine",
        file,
    );
    bind_version(&wine_versions, &wine);
    controls.append(&wine_box);

    let install = gtk::Button::with_label("Починить игру");
    install.set_halign(gtk::Align::Start);
    let maintenance = gtk::Box::new(gtk::Orientation::Vertical, 10);
    maintenance.add_css_class("settings-card");
    let maintenance_title = gtk::Label::new(Some("Файлы игры"));
    maintenance_title.add_css_class("heading");
    maintenance_title.set_xalign(0.0);
    maintenance.append(&maintenance_title);
    let game_path = gtk::Entry::new();
    game_path.set_editable(false);
    game_path.set_hexpand(true);
    let path_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    path_row.append(&game_path);
    let open_game = gtk::Button::from_icon_name("folder-open-symbolic");
    open_game.set_tooltip_text(Some("Открыть папку игры"));
    path_row.append(&open_game);
    settings_row(&maintenance, "Папка игры", &path_row);
    let components = gtk::Button::with_label("Установить компоненты Wine");
    components.set_halign(gtk::Align::Start);
    components.set_tooltip_text(Some(
        "Устанавливает DirectX 9, Visual C++ и шрифты в игровой Wine-префикс.",
    ));
    let prefix_action = gtk::Button::with_label("Переместить префикс и сборки");
    prefix_action.set_halign(gtk::Align::Start);
    maintenance.append(&prefix_action);
    maintenance.append(&install);
    maintenance.append(&components);
    runner_page.append(&maintenance);

    let compatibility = gtk::Box::new(gtk::Orientation::Vertical, 8);
    compatibility.add_css_class("settings-card");
    let caption = gtk::Label::new(Some("Совместимость и производительность"));
    caption.set_xalign(0.0);
    caption.add_css_class("heading");
    compatibility.append(&caption);
    let wayland = gtk::CheckButton::with_label("Wayland в Wayland-сессии");
    wayland.set_active(!settings.disable_wayland);
    compatibility.append(&wayland);
    let gamemode = gtk::CheckButton::with_label("GameMode");
    gamemode.set_active(settings.gamemode);
    compatibility.append(&gamemode);
    let mangohud = gtk::CheckButton::with_label("MangoHud");
    mangohud.set_active(settings.mangohud);
    compatibility.append(&mangohud);
    let discord_bridge = gtk::CheckButton::with_label("Discord Rich Presence через мост");
    discord_bridge.set_active(settings.discord_bridge);
    discord_bridge.set_tooltip_text(Some(
        "Передаёт статус из игры в запущенный Discord. В игре включи настройку Discord.",
    ));
    compatibility.append(&discord_bridge);
    let fps_row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    fps_row.append(&gtk::Label::new(Some("Лимит FPS · 0 без ограничения")));
    let fps = gtk::SpinButton::with_range(0.0, 1000.0, 1.0);
    fps.set_value(f64::from(settings.fps_limit));
    fps_row.append(&fps);
    compatibility.append(&fps_row);
    add_settings_page(
        &settings_pages,
        "compatibility",
        "Совместимость",
        &compatibility,
    );

    let auto_cleanup = gtk::CheckButton::with_label("Автоочистка");
    auto_cleanup.set_active(settings.auto_cleanup);
    auto_cleanup.set_tooltip_text(Some(
        "Перед обновлением удаляет неофициальные моды, установленные через AGL Rust, и восстанавливает заменённые файлы.",
    ));
    let options_stack = gtk::Stack::new();
    let arizona_flags = game_options(
        &options_stack,
        "arizona",
        &settings.arizona_flags,
        Some(&auto_cleanup),
    );
    let rodina_flags = game_options(&options_stack, "rodina", &settings.rodina_flags, None);
    let project_options = gtk::Box::new(gtk::Orientation::Vertical, 9);
    project_options.add_css_class("settings-card");
    project_options.append(&options_stack);
    add_settings_page(&settings_pages, "game", "Параметры игры", &project_options);
    options_stack.set_visible_child_name(if settings.rodina { "rodina" } else { "arizona" });
    rodina.connect_toggled(move |rodina| {
        options_stack.set_visible_child_name(if rodina.is_active() {
            "rodina"
        } else {
            "arizona"
        });
    });

    let settings_status = gtk::Label::new(None);
    settings_status.add_css_class("secondary-text");
    settings_status.set_xalign(0.0);
    settings_status.set_wrap(true);
    settings_status.set_hexpand(true);

    let tools = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let log = gtk::Button::with_label("Открыть журнал");
    tools.add_css_class("settings-actions");
    tools.append(&log);
    let settings_footer = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    settings_footer.add_css_class("settings-footer");
    settings_footer.append(&settings_status);
    settings_footer.append(&tools);
    settings_layout.append(&settings_footer);

    let fields = Rc::new(Fields {
        runner: runner.clone(),
        wine,
        proton,
        gamemode,
        mangohud,
        wayland: wayland.clone(),
        fps,
        arizona_root: std::cell::RefCell::new(settings.arizona_root.clone()),
        rodina_root: std::cell::RefCell::new(settings.rodina_root.clone()),
        prefix_override: std::cell::RefCell::new(settings.prefix_override.clone()),
        discord_bridge,
        auto_cleanup,
        nickname: nickname.clone(),
        server,
        rodina_server,
        rodina,
        arizona_flags,
        rodina_flags,
    });
    build_menu(&menu_button, &window, &status, &fields, {
        let rodina = fields.rodina.downgrade();
        move || {
            if let Some(rodina) = rodina.upgrade() {
                update_project(&rodina);
            }
        }
    });
    let update_rows = move |runner: &gtk::DropDown| {
        let proton = runner.selected() == 0;
        proton_box.set_visible(proton);
        wine_box.set_visible(!proton);
        wayland.set_visible(proton);
    };
    update_rows(&runner);
    runner.connect_selected_notify(update_rows);

    let update_checks = start_update_checks(&fields.read());
    // Refresh on project changes and when an installation finishes in another window.
    let last_game_state = Rc::new(std::cell::Cell::new(None));
    let active_job = Rc::new(std::cell::RefCell::new(None::<ActiveJob>));
    let choosing_folder = Rc::new(std::cell::Cell::new(false));
    let refresh_game_state = {
        let fields = Rc::downgrade(&fields);
        let play = play.downgrade();
        let status = status.downgrade();
        let last_game_state = last_game_state.clone();
        let update_checks = update_checks.clone();
        let active_job = active_job.clone();
        let choosing_folder = choosing_folder.clone();
        move || {
            let (Some(fields), Some(play), Some(status)) =
                (fields.upgrade(), play.upgrade(), status.upgrade())
            else {
                return false;
            };
            if choosing_folder.get() || active_job.borrow().is_some() {
                return true;
            }
            let rodina = fields.rodina.is_active();
            let project = if rodina { "rodina" } else { "arizona" };
            let installed = launch::installed_game(project).is_some();
            let update = update_checks[usize::from(rodina)].get();
            play.set_sensitive(!installed || update != UpdateState::Checking);
            let state = Some((rodina, installed, update));
            if last_game_state.replace(state) != state {
                show_game_state(&play, &status, installed, update);
            }
            true
        }
    };
    refresh_game_state();
    if !startup_status.is_empty() {
        status.set_text(&startup_status);
    }
    let apply_settings = {
        let fields = Rc::downgrade(&fields);
        let status = settings_status.downgrade();
        move || {
            if let Some(fields) = fields.upgrade() {
                let result = fields.read().save();
                if let Some(status) = status.upgrade() {
                    match result {
                        Err(error) => {
                            status.set_text(&format!("Ошибка сохранения параметров: {error}"))
                        }
                        Ok(()) if status.label().starts_with("Ошибка сохранения параметров:") =>
                        {
                            status.set_text("");
                        }
                        Ok(()) => {}
                    }
                }
            }
        }
    };
    for option in fields
        .arizona_flags
        .iter()
        .chain(&fields.rodina_flags)
        .chain([
            &fields.auto_cleanup,
            &fields.gamemode,
            &fields.mangohud,
            &fields.wayland,
            &fields.discord_bridge,
        ])
    {
        let apply = apply_settings.clone();
        option.connect_toggled(move |_| apply());
    }
    for entry in [&fields.wine, &fields.proton] {
        let apply = apply_settings.clone();
        entry.connect_changed(move |_| apply());
    }
    let apply = apply_settings.clone();
    runner.connect_selected_notify(move |_| apply());
    fields.fps.connect_value_changed(move |_| apply_settings());
    fields.rodina.connect_toggled({
        let refresh = refresh_game_state.clone();
        move |_| {
            refresh();
        }
    });
    glib::timeout_add_local(Duration::from_secs(2), move || {
        if refresh_game_state() {
            glib::ControlFlow::Continue
        } else {
            glib::ControlFlow::Break
        }
    });

    log.connect_clicked({
        let status = settings_status.clone();
        move |_| open_path(&launch::log_path(), &status)
    });
    let reset_wine = Rc::new(std::cell::Cell::new(false));
    window.connect_close_request({
        let active_job = active_job.clone();
        move |_| {
            let mut active = active_job.borrow_mut();
            if active.as_ref().is_some_and(|job| job.downloading) {
                if let Some(mut job) = active.take() {
                    let _ = job.child.kill();
                    let _ = job.child.wait();
                }
            }
            glib::Propagation::Proceed
        }
    });
    let refresh_game_path = {
        let fields = Rc::downgrade(&fields);
        let game_path = game_path.downgrade();
        let open_game = open_game.downgrade();
        move || {
            if let (Some(fields), Some(entry), Some(button)) =
                (fields.upgrade(), game_path.upgrade(), open_game.upgrade())
            {
                let settings = fields.read();
                let project = if settings.rodina { "rodina" } else { "arizona" };
                let path = settings.game_directory(project);
                entry.set_text(&path.to_string_lossy());
                entry.set_tooltip_text(Some(&path.to_string_lossy()));
                button.set_sensitive(path.is_dir());
            }
        }
    };
    preferences.connect_map({
        let refresh = refresh_game_path.clone();
        move |_| refresh()
    });
    fields.rodina.connect_toggled({
        let refresh = refresh_game_path.clone();
        move |_| refresh()
    });
    open_game.connect_clicked({
        let fields = fields.clone();
        let status = settings_status.clone();
        move |_| {
            let settings = fields.read();
            let project = if settings.rodina { "rodina" } else { "arizona" };
            open_path(&settings.game_directory(project), &status);
        }
    });
    components.connect_clicked({
        let fields = fields.clone();
        let status = settings_status.clone();
        let play = play.downgrade();
        let install = install.downgrade();
        let choosing_folder = choosing_folder.clone();
        let active_job = active_job.clone();
        move |button| {
            if choosing_folder.get() || active_job.borrow().is_some() {
                return;
            }
            let child = match fields.read().spawn_components() {
                Ok(child) => child,
                Err(error) => {
                    status.set_text(&error.to_string());
                    return;
                }
            };
            *active_job.borrow_mut() = Some(ActiveJob {
                child,
                downloading: false,
                cancelled: false,
            });
            status.set_text("Установка компонентов Wine…");
            let button = button.downgrade();
            for control in [&play, &install, &button] {
                if let Some(control) = control.upgrade() {
                    control.set_sensitive(false);
                }
            }
            let active_job = active_job.clone();
            let status = status.clone();
            let play = play.clone();
            let install = install.clone();
            glib::timeout_add_local(Duration::from_millis(300), move || {
                let mut active = active_job.borrow_mut();
                let Some(job) = active.as_mut() else {
                    return glib::ControlFlow::Break;
                };
                let message = match job.child.try_wait() {
                    Ok(None) => return glib::ControlFlow::Continue,
                    Ok(Some(exit)) if exit.success() => "Компоненты Wine установлены.".to_owned(),
                    Ok(Some(exit)) => {
                        format!("Установка компонентов завершилась с ошибкой ({exit}). См. журнал.")
                    }
                    Err(error) => format!("Не удалось проверить установку компонентов: {error}"),
                };
                active.take();
                status.set_text(&message);
                for control in [&play, &install, &button] {
                    if let Some(control) = control.upgrade() {
                        control.set_sensitive(true);
                    }
                }
                glib::ControlFlow::Break
            });
        }
    });
    prefix_action.connect_clicked({
        let preferences = preferences.downgrade();
        let fields = fields.clone();
        let status = settings_status.clone();
        let play = play.downgrade();
        let install = install.downgrade();
        let choosing_folder = choosing_folder.clone();
        let active_job = active_job.clone();
        let refresh_game_path = refresh_game_path.clone();
        move |button| {
            if choosing_folder.get() || active_job.borrow().is_some() {
                return;
            }
            let Some(parent) = preferences.upgrade() else {
                return;
            };
            let settings = fields.read();
            let source = settings.prefix_directory();
            if !source.join("system.reg").is_file() || !source.join("drive_c").is_dir() {
                status.set_text("Wine-префикс недоступен. Проверь диск или сначала запусти игру.");
                return;
            }
            choosing_folder.set(true);
            let choosing_folder = choosing_folder.clone();
            let fields = fields.clone();
            let status = status.clone();
            let refresh_game_path = refresh_game_path.clone();
            let play = play.clone();
            let install = install.clone();
            let button = button.downgrade();
            glib::MainContext::default().spawn_local(async move {
                let Some(folder) =
                    choose_storage_folder(&parent, &settings, "prefix", "Переместить сюда").await
                else {
                    choosing_folder.set(false);
                    return;
                };
                if folder.to_str().is_none() {
                    choosing_folder.set(false);
                    status.set_text("Путь к диску должен быть в UTF-8.");
                    return;
                }
                let target = folder.join("agl-rust-prefix");
                let old = source.canonicalize().unwrap_or_else(|_| source.clone());
                let extra_games: Vec<_> = ["arizona", "rodina"]
                    .into_iter()
                    .filter_map(|project| settings.installed_game(project))
                    .filter(|game| {
                        !game
                            .canonicalize()
                            .unwrap_or_else(|_| game.clone())
                            .starts_with(&old)
                    })
                    .collect();
                let move_arizona = extra_games.iter().any(|game| game.ends_with("arizona"));
                let move_rodina = extra_games.iter().any(|game| game.ends_with("rodina"));
                let receiver =
                    storage::relocate_prefix(source.clone(), target.clone(), extra_games);
                let save_location = move || {
                    let mut current = fields.read();
                    current
                        .relocate_prefix(&source, &target)
                        .map_err(|error| error.to_string())?;
                    let game_root = target.join("agl-games").to_string_lossy().into_owned();
                    if move_arizona {
                        current.arizona_root.clone_from(&game_root);
                    }
                    if move_rodina {
                        current.rodina_root = game_root;
                    }
                    current.save().map_err(|error| error.to_string())?;
                    fields.set_storage(false, current.arizona_root);
                    fields.set_storage(true, current.rodina_root);
                    fields.prefix_override.replace(current.prefix_override);
                    Ok::<_, String>(())
                };
                for control in [&play, &install, &button] {
                    if let Some(control) = control.upgrade() {
                        control.set_sensitive(false);
                    }
                }
                status.set_text("Копирование префикса и сборок…");
                let mut save_error = None;
                glib::timeout_add_local(Duration::from_millis(150), move || {
                    let message = match receiver.try_recv() {
                        Ok(storage::MoveEvent::Copied(decision)) => {
                            if play.upgrade().is_none() {
                                let _ = decision.send(false);
                                return glib::ControlFlow::Break;
                            }
                            let result = save_location();
                            let _ = decision.send(result.is_ok());
                            save_error = result.err();
                            if save_error.is_none() {
                                status.set_text("Новый путь сохранён. Удаление старой копии…");
                            }
                            return glib::ControlFlow::Continue;
                        }
                        Ok(storage::MoveEvent::Finished(Ok(()))) => match &save_error {
                            Some(error) => {
                                format!("Новый путь не сохранён. Обе копии на месте. {error}")
                            }
                            None => "Префикс и сборки перенесены.".into(),
                        },
                        Ok(storage::MoveEvent::Finished(Err(error))) => error,
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            return glib::ControlFlow::Continue
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            "Перенос прерван.".into()
                        }
                    };
                    choosing_folder.set(false);
                    for control in [&play, &install, &button] {
                        if let Some(control) = control.upgrade() {
                            control.set_sensitive(true);
                        }
                    }
                    refresh_game_path();
                    status.set_text(&message);
                    glib::ControlFlow::Break
                });
            });
        }
    });
    for (button, installing) in [(&play, false), (&install, true)] {
        let fields = fields.clone();
        let status = status.clone();
        let play = play.downgrade();
        let install = install.downgrade();
        let settings_controls = controls.downgrade();
        let progress_bar = progress_bar.clone();
        let last_game_state = last_game_state.clone();
        let active_job = active_job.clone();
        let reset_wine = reset_wine.clone();
        let update_checks = update_checks.clone();
        let picker_parent = if installing {
            preferences.downgrade()
        } else {
            window.clone().upcast::<gtk::Window>().downgrade()
        };
        let request_fields = fields.clone();
        let request_checks = update_checks.clone();
        let choosing_folder = choosing_folder.clone();
        let request_status = status.clone();
        let request_job = active_job.clone();
        let start = Rc::new(move |settings: Settings, downloading: bool| {
            let (Some(play), Some(install), Some(settings_controls)) = (
                play.upgrade(),
                install.upgrade(),
                settings_controls.upgrade(),
            ) else {
                return;
            };
            let project = if settings.rodina { "rodina" } else { "arizona" };
            let index = usize::from(settings.rodina);
            let game_exit = (!downloading)
                .then(|| launch::GameExitLog::capture(&settings.game_directory(project)));

            let saved = settings.save();
            if downloading {
                if let Err(error) = &saved {
                    status.set_text(&format!("Не удалось сохранить папку загрузки: {error}"));
                    return;
                }
            }
            let log_start = std::fs::metadata(launch::log_path()).map_or(0, |file| file.len());
            let child = match settings.spawn(downloading, !downloading && reset_wine.replace(false))
            {
                Ok(child) => child,
                Err(error) => {
                    let mut message = format!("Ошибка запуска: {error}");
                    if let Err(error) = saved {
                        message.push_str(&format!("\nОшибка сохранения: {error}"));
                    }
                    status.set_text(&message);
                    return;
                }
            };
            *active_job.borrow_mut() = Some(ActiveJob {
                child,
                downloading,
                cancelled: false,
            });
            let note = saved
                .err()
                .map(|error| format!("\nОшибка сохранения: {error}"))
                .unwrap_or_default();
            let initial_status = if downloading {
                "Подготовка загрузки…"
            } else {
                "Подготовка запуска…"
            };
            status.set_text(&format!("{initial_status}{note}"));
            progress_bar.set_fraction(0.0);
            progress_bar.set_visible(true);
            play.set_label(if downloading {
                "Отменить"
            } else {
                "Запуск…"
            });
            play.set_sensitive(downloading);
            if downloading {
                install.set_label("Отменить загрузку");
            }
            install.set_sensitive(downloading);
            settings_controls.set_sensitive(false);

            let status = status.clone();
            let progress_bar = progress_bar.clone();
            let fields = fields.clone();
            let last_game_state = last_game_state.clone();
            let active_job = active_job.clone();
            let reset_wine = reset_wine.clone();
            let update_checks = update_checks.clone();
            glib::timeout_add_local(Duration::from_millis(300), move || {
                let mut active = active_job.borrow_mut();
                let Some(job) = active.as_mut() else {
                    return glib::ControlFlow::Break;
                };
                let outcome = job.child.try_wait();
                if downloading && matches!(&outcome, Ok(Some(exit)) if exit.success()) {
                    update_checks[index].set(UpdateState::Current);
                }
                let message = match outcome {
                    Ok(None) if job.cancelled => return glib::ControlFlow::Continue,
                    Ok(None) => {
                        let fraction =
                            launch::winello_progress(log_start).and_then(|(stage, fraction)| {
                                status.set_text(&format!("{stage}{note}"));
                                fraction
                            });
                        if let Some(fraction) = fraction {
                            progress_bar.set_fraction(fraction);
                        } else {
                            progress_bar.pulse();
                        }
                        return glib::ControlFlow::Continue;
                    }
                    Ok(Some(exit)) if exit.success() && downloading => "Файлы игры готовы".into(),
                    Ok(Some(_)) if job.cancelled => {
                        update_checks[index].set(UpdateState::Available);
                        "Загрузка отменена. Нажми «Обновить», чтобы продолжить.".into()
                    }
                    Ok(Some(exit))
                        if exit.code() == Some(9)
                            && game_exit
                                .as_ref()
                                .is_some_and(launch::GameExitLog::clean_exit) =>
                    {
                        "Игра завершена.".into()
                    }
                    Ok(Some(exit)) if exit.success() => "Игра завершена.".into(),
                    Ok(Some(exit)) if downloading => launch::download_error(log_start)
                        .unwrap_or_else(|| {
                            format!("Загрузка завершилась с ошибкой ({exit}). См. журнал.")
                        }),
                    Ok(Some(_)) if launch::wine_version_mismatch(log_start) => {
                        reset_wine.set(true);
                        "В префиксе работает wineserver другой версии. Нажми «Перезапустить Wine»."
                            .into()
                    }
                    Ok(Some(exit)) if exit.code() == Some(3) => {
                        "Игровые файлы не готовы. Нажми «Обновить».".into()
                    }
                    Ok(Some(exit)) => format!("Процесс завершился с ошибкой ({exit}). См. журнал."),
                    Err(error) => format!("Ошибка проверки процесса: {error}"),
                };
                active.take();
                status.set_text(&format!("{message}{note}"));
                let current = if fields.rodina.is_active() {
                    "rodina"
                } else {
                    "arizona"
                };
                let installed = launch::installed_game(current).is_some();
                let update = update_checks[usize::from(fields.rodina.is_active())].get();
                play.set_sensitive(!installed || update != UpdateState::Checking);
                play.set_label(if installed && update == UpdateState::Checking {
                    "Проверка…"
                } else if !installed || update == UpdateState::Available {
                    "Обновить"
                } else if reset_wine.get() {
                    "Перезапустить Wine"
                } else {
                    "Играть"
                });
                last_game_state.set(Some((fields.rodina.is_active(), installed, update)));
                progress_bar.set_visible(false);
                install.set_label("Починить игру");
                install.set_sensitive(true);
                settings_controls.set_sensitive(true);
                glib::ControlFlow::Break
            });
        });
        button.connect_clicked(move |button| {
            if let Some(job) = request_job.borrow_mut().as_mut() {
                if job.downloading && !job.cancelled {
                    match job.child.kill() {
                        Ok(()) => {
                            job.cancelled = true;
                            button.set_sensitive(false);
                            request_status.set_text("Отмена загрузки…");
                        }
                        Err(error) => request_status
                            .set_text(&format!("Не удалось отменить загрузку: {error}")),
                    }
                }
                return;
            }
            if choosing_folder.get() {
                return;
            }
            let settings = request_fields.read();
            let project = if settings.rodina { "rodina" } else { "arizona" };
            let installed = settings.installed_game(project).is_some();
            let game_directory = settings.game_directory(project);
            let prefix = settings.prefix_directory();
            let prefix_selected = if settings.prefix_override.is_empty() {
                prefix.join("system.reg").is_file()
            } else {
                prefix.is_dir()
            };
            let missing_prefix = !settings.prefix_override.is_empty()
                && prefix.try_exists().is_ok_and(|exists| !exists);
            let reselect_disk = missing_prefix
                && [prefix.parent(), game_directory.parent()]
                    .into_iter()
                    .flatten()
                    .any(std::path::Path::is_dir);
            let update = request_checks[usize::from(settings.rodina)].get();
            if !installing && installed && update == UpdateState::Checking {
                return;
            }
            let downloading = installing || !installed || update == UpdateState::Available;
            let has_partial_download = game_directory.join(".arizona-parts").is_dir();
            if reselect_disk
                || (!installed
                    && !prefix_selected
                    && !settings.has_saved_game_root(project)
                    && !has_partial_download)
            {
                let Some(parent) = picker_parent.upgrade() else {
                    return;
                };
                choosing_folder.set(true);
                let choosing_folder = choosing_folder.clone();
                let fields = request_fields.clone();
                let start = start.clone();
                let status = request_status.clone();
                glib::MainContext::default().spawn_local(async move {
                    let accept = if downloading {
                        "Скачать сюда"
                    } else {
                        "Выбрать диск"
                    };
                    let chosen = choose_storage_folder(&parent, &settings, project, accept).await;
                    choosing_folder.set(false);
                    if let Some(folder) = chosen {
                        let mut settings = settings;
                        if folder.to_str().is_none() {
                            status.set_text("Путь к диску должен быть в UTF-8.");
                            return;
                        }
                        let target = folder.join("agl-rust-prefix");
                        if let Err(error) = std::fs::create_dir(&target) {
                            status.set_text(&format!(
                                "Не удалось создать папку Wine-префикса: {error}"
                            ));
                            return;
                        }
                        if let Err(error) = settings.relocate_prefix(&prefix, &target) {
                            status.set_text(&error.to_string());
                            return;
                        }
                        // Reuse a previous download if the same storage directory was selected.
                        if game_directory.parent() != Some(folder.as_path())
                            || !game_directory.is_dir()
                        {
                            if settings.rodina {
                                settings.rodina_root.clear();
                            } else {
                                settings.arizona_root.clear();
                            }
                        }
                        fields.set_storage(false, settings.arizona_root.clone());
                        fields.set_storage(true, settings.rodina_root.clone());
                        fields
                            .prefix_override
                            .replace(settings.prefix_override.clone());
                        let downloading = downloading || settings.installed_game(project).is_none();
                        start(settings, downloading);
                    }
                });
            } else {
                start(settings, downloading);
            }
        });
    }

    let css = gtk::CssProvider::new();
    css.load_from_data(include_str!("style.css"));
    gtk::style_context_add_provider_for_display(
        &gtk::prelude::WidgetExt::display(&window),
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    window.present();
}

fn main() -> glib::ExitCode {
    if let Err(error) = install_project_icons() {
        eprintln!("Не удалось установить значки AGL Rust: {error}");
    }
    if let Err(error) = fonts::register(&launch::cache_dir()) {
        eprintln!("Не удалось загрузить встроенные шрифты: {error}");
    }
    let app = gtk::Application::builder()
        .application_id("io.github.gadgetn1k.ArizonaLinuxLauncher")
        .build();
    app.connect_activate(build_ui);
    app.run()
}
