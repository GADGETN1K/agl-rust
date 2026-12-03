use gtk::glib;
use gtk::prelude::*;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::Duration;

fn request(
    kind: &'static str,
    project: &'static str,
    render: impl FnOnce(Option<String>) + 'static,
) {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let data = Command::new("python3")
            .args([
                "-I",
                "-c",
                concat!(
                    include_str!("../vendor/image-cache.py"),
                    "\n",
                    include_str!("../vendor/official-content.py")
                ),
                kind,
                project,
            ])
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| String::from_utf8(output.stdout).ok());
        let _ = sender.send(data);
    });
    let mut render = Some(render);
    glib::timeout_add_local(Duration::from_millis(200), move || {
        let data = match receiver.try_recv() {
            Ok(data) => data,
            Err(std::sync::mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
        };
        if let Some(render) = render.take() {
            render(data);
        }
        glib::ControlFlow::Break
    });
}

fn news_links<'a>(row: &gtk::Box, entries: impl Iterator<Item = (&'a str, &'a str, &'a str)>) {
    while let Some(child) = row.first_child() {
        row.remove(&child);
    }
    for (title, url, image) in entries.take(2) {
        let link = gtk::LinkButton::with_label(url, title);
        link.set_tooltip_text(Some(title));
        link.add_css_class("news-card");
        let preview = gtk::Overlay::new();
        preview.set_overflow(gtk::Overflow::Hidden);
        let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
        frame.add_css_class("news-cover-frame");
        preview.set_child(Some(&frame));
        if !image.is_empty() {
            if let Ok(texture) = gtk::gdk::Texture::from_filename(image) {
                let picture = gtk::Picture::for_paintable(&texture);
                picture.set_content_fit(gtk::ContentFit::Cover);
                preview.add_overlay(&picture);
            }
        }
        let caption = gtk::Label::new(Some(title));
        caption.add_css_class("news-caption");
        caption.set_xalign(0.0);
        caption.set_valign(gtk::Align::End);
        caption.set_wrap(true);
        caption.set_lines(2);
        caption.set_ellipsize(gtk::pango::EllipsizeMode::End);
        preview.add_overlay(&caption);
        link.set_child(Some(&preview));
        row.append(&link);
    }
}

pub fn news() -> gtk::Stack {
    let stack = gtk::Stack::new();
    for (project, fallback) in [
        (
            "arizona",
            &[
                ("Winter Crown", "https://chatwoot.arizona-rp.com/hc/arizona-rp/articles/1796111324-wintercrown_-82be6aa7"),
                ("Эпицентр зла", "https://chatwoot.arizona-rp.com/hc/arizona-rp/articles/1793490817-halloween_2026"),
            ][..],
        ),
        ("rodina", &[("Новости Родины", "https://rodina-rp.com/")][..]),
    ] {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        news_links(&row, fallback.iter().map(|&(title, url)| (title, url, "")));
        stack.add_named(&row, Some(project));
        let row = row.downgrade();
        request("news", project, move |data| {
            if let (Some(row), Some(data)) = (row.upgrade(), data) {
                let mut entries = data.lines().filter_map(|line| {
                    let mut fields = line.splitn(3, '\t');
                    Some((fields.next()?, fields.next()?, fields.next().unwrap_or_default()))
                }).peekable();
                if entries.peek().is_some() {
                    news_links(&row, entries);
                }
            }
        });
    }
    stack
}

enum ModOperation {
    Progress(String),
    Finished(Result<(), String>),
}

fn mod_button(
    project: &'static str,
    directory: &std::path::Path,
    id: &str,
    status: &gtk::Label,
    auto_cleanup: bool,
) -> gtk::Button {
    let directory = directory.to_owned();
    let id = id.to_owned();
    let record = directory.join(".arizona-mods").join(format!("mod-{id}"));
    let label = |installed| {
        if installed {
            "Удалить"
        } else {
            "Установить"
        }
    };
    let button = gtk::Button::with_label(label(record.is_dir()));
    button.add_css_class("mod-action");
    if !record.is_dir() {
        button.add_css_class("suggested-action");
    }
    button.set_valign(gtk::Align::Center);
    let status = status.downgrade();
    button.connect_clicked(move |button| {
        let removing = record.is_dir();
        let action = if removing {
            "mod-remove"
        } else {
            "mod-install"
        };
        button.set_sensitive(false);
        button.set_label(if removing {
            "Удаление…"
        } else {
            "Установка…"
        });
        if let Some(status) = status.upgrade() {
            status.set_text(if removing {
                "Восстанавливаю файлы игры…"
            } else {
                "Получаю список файлов мода…"
            });
        }

        let (sender, receiver) = std::sync::mpsc::channel();
        let directory = directory.clone();
        let id = id.clone();
        std::thread::spawn(move || {
            let result = (|| -> Result<(), String> {
                let mut child = Command::new("python3")
                    .args([
                        "-I",
                        "-c",
                        concat!(
                            include_str!("../vendor/game-download.py"),
                            "\n",
                            include_str!("../vendor/game-mods.py")
                        ),
                        action,
                        project,
                    ])
                    .arg(directory)
                    .arg(id)
                    .env("AGL_AUTO_CLEANUP", if auto_cleanup { "1" } else { "0" })
                    .stdout(Stdio::piped())
                    .spawn()
                    .map_err(|error| error.to_string())?;
                let mut failure = None;
                if let Some(output) = child.stdout.take() {
                    for line in BufReader::new(output).lines().map_while(Result::ok) {
                        if let Some(progress) = line.strip_prefix("MOD_STATUS\t") {
                            let _ = sender.send(ModOperation::Progress(progress.to_owned()));
                        } else if let Some(error) = line.strip_prefix("MOD_ERROR\t") {
                            failure = Some(error.to_owned());
                        }
                    }
                }
                let exit = child.wait().map_err(|error| error.to_string())?;
                if exit.success() {
                    Ok(())
                } else {
                    Err(failure
                        .unwrap_or_else(|| format!("Операция завершилась с ошибкой ({exit}).")))
                }
            })();
            let _ = sender.send(ModOperation::Finished(result));
        });
        let button = button.downgrade();
        let record = record.clone();
        let status = status.clone();
        glib::timeout_add_local(Duration::from_millis(150), move || {
            let message = loop {
                match receiver.try_recv() {
                    Ok(ModOperation::Progress(progress)) => {
                        if let Some(status) = status.upgrade() {
                            status.set_text(&progress);
                        }
                    }
                    Ok(ModOperation::Finished(Ok(()))) if removing => break "Мод удалён.".into(),
                    Ok(ModOperation::Finished(Ok(()))) => break "Мод установлен.".into(),
                    Ok(ModOperation::Finished(Err(error))) => break error,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        return glib::ControlFlow::Continue;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        break "Операция прервана.".into();
                    }
                }
            };
            if let Some(button) = button.upgrade() {
                let installed = record.is_dir();
                button.set_label(label(installed));
                if installed {
                    button.remove_css_class("suggested-action");
                } else {
                    button.add_css_class("suggested-action");
                }
                button.set_sensitive(true);
            }
            if let Some(status) = status.upgrade() {
                status.set_text(&message);
            }
            glib::ControlFlow::Break
        });
    });
    button
}

fn installed_loaders(directory: &std::path::Path) -> u8 {
    let entries = |path: &std::path::Path| {
        std::fs::read_dir(path)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
    };
    let mut loaders = 0;
    for entry in entries(directory).chain(
        entries(directory)
            .filter(|entry| entry.file_name().eq_ignore_ascii_case("scripts"))
            .flat_map(|entry| entries(&entry.path())),
    ) {
        let name = entry.file_name();
        let kind = if name.eq_ignore_ascii_case("modloader.asi") {
            1
        } else if name.eq_ignore_ascii_case("moonloader.asi") {
            2
        } else {
            continue;
        };
        if entry
            .path()
            .metadata()
            .is_ok_and(|info| info.is_file() && info.len() > 0)
        {
            loaders |= kind;
        }
    }
    loaders
}

#[derive(Clone)]
struct ModCard {
    picture: glib::WeakRef<gtk::Picture>,
    button: glib::WeakRef<gtk::Button>,
    record: std::path::PathBuf,
    requires: Option<u8>,
    auto_cleanup: bool,
    requirements_hint: Option<glib::WeakRef<gtk::Label>>,
    cleanup_confirm: Option<glib::WeakRef<gtk::CheckButton>>,
}

impl ModCard {
    fn refresh_action(&self, installed: u8) {
        let (Some(button), Some(required)) = (self.button.upgrade(), self.requires) else {
            return;
        };
        if matches!(button.label().as_deref(), Some("Установка…" | "Удаление…"))
        {
            return;
        }
        let missing = if self.record.is_dir() {
            0
        } else {
            required & !installed
        };
        let reason = match missing {
            1 => Some("Требуется ModLoader"),
            2 => Some("Требуется MoonLoader"),
            3 => Some("Нужны ModLoader и MoonLoader"),
            _ if !self.record.is_dir() && self.auto_cleanup => {
                Some("Отключи «Автоочистку» в разделе «Параметры Arizona».")
            }
            _ if !self.record.is_dir()
                && self
                    .cleanup_confirm
                    .as_ref()
                    .and_then(glib::WeakRef::upgrade)
                    .is_some_and(|check| !check.is_active()) =>
            {
                Some("Сначала отключи автоочистку в официальном лаунчере.")
            }
            _ => None,
        };
        let action = if self.record.is_dir() {
            "Удалить"
        } else {
            "Установить"
        };
        if let Some(hint) = self
            .requirements_hint
            .as_ref()
            .and_then(glib::WeakRef::upgrade)
        {
            hint.set_text(reason.unwrap_or_default());
            hint.set_visible(reason.is_some());
            button.set_label(action);
        } else {
            button.set_label(reason.unwrap_or(action));
        }
        button.set_tooltip_text(reason);
        button.set_sensitive(reason.is_none());
    }
}

fn arzmarket_page(directory: &std::path::Path) -> (gtk::Box, ModCard) {
    const ID: &str = "community-arzmarket";
    let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
    page.set_margin_top(12);
    let card = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    card.add_css_class("settings-card");
    let preview = gtk::Overlay::new();
    preview.add_css_class("mod-thumbnail");
    preview.set_overflow(gtk::Overflow::Hidden);
    preview.set_valign(gtk::Align::Start);
    let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
    frame.set_size_request(240, 135);
    let placeholder = gtk::Image::from_icon_name("image-x-generic-symbolic");
    placeholder.set_pixel_size(28);
    placeholder.set_vexpand(true);
    placeholder.set_valign(gtk::Align::Center);
    frame.append(&placeholder);
    preview.set_child(Some(&frame));
    let picture = gtk::Picture::new();
    picture.set_content_fit(gtk::ContentFit::Cover);
    preview.add_overlay(&picture);
    card.append(&preview);
    request("arzmarket-cover", "arizona", {
        let picture = picture.downgrade();
        move |path| {
            if let (Some(picture), Some(path)) = (picture.upgrade(), path) {
                if let Ok(texture) = gtk::gdk::Texture::from_filename(path.trim()) {
                    picture.set_paintable(Some(&texture));
                }
            }
        }
    });

    let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
    body.set_hexpand(true);
    let title = gtk::Label::new(Some("ArzMarket"));
    title.add_css_class("heading");
    title.set_xalign(0.0);
    body.append(&title);
    let description = gtk::Label::new(Some(
        "Скрипт FREYM1337 для рынка Arizona PC. После установки введи /crr в чате игры.",
    ));
    description.add_css_class("secondary-text");
    description.set_xalign(0.0);
    description.set_wrap(true);
    body.append(&description);
    let shared_install = directory
        .parent()
        .filter(|path| path.ends_with("bin"))
        .and_then(std::path::Path::parent)
        .is_some_and(|path| {
            path.join("Arizona Games Launcher.exe").is_file()
                || path.ends_with("Arizona Games Launcher")
        });
    let cleanup = gtk::CheckButton::with_label(if shared_install {
        "В официальном лаунчере автоочистка отключена"
    } else {
        "Автоочистка в AGL Rust отключена"
    });
    cleanup.set_active(!shared_install);
    cleanup.set_sensitive(shared_install);
    if shared_install {
        body.append(&cleanup);
    }
    let hint = gtk::Label::new(None);
    hint.add_css_class("secondary-text");
    hint.set_wrap(true);
    hint.set_xalign(0.0);
    body.append(&hint);
    let status = gtk::Label::new(None);
    status.add_css_class("secondary-text");
    status.set_wrap(true);
    status.set_xalign(0.0);

    let auto_cleanup = crate::launch::Settings::load().is_ok_and(|settings| settings.auto_cleanup);
    let install = mod_button("arizona", directory, ID, &status, auto_cleanup);
    install.set_halign(gtk::Align::Start);
    body.append(&install);
    card.append(&body);
    page.append(&card);
    page.append(&status);
    let state = ModCard {
        picture: glib::WeakRef::new(),
        button: install.downgrade(),
        record: directory.join(".arizona-mods").join(format!("mod-{ID}")),
        requires: Some(2),
        auto_cleanup,
        requirements_hint: Some(hint.downgrade()),
        cleanup_confirm: Some(cleanup.downgrade()),
    };
    if shared_install {
        let state = state.clone();
        let directory = directory.to_owned();
        cleanup.connect_toggled(move |_| state.refresh_action(installed_loaders(&directory)));
    }
    (page, state)
}

pub fn show_mods(parent: &gtk::ApplicationWindow, project: &'static str) {
    let Some(directory) = crate::launch::installed_game(project) else {
        return;
    };
    let title = if project == "rodina" {
        "Модификации · Родина"
    } else {
        "Модификации · Arizona"
    };
    for window in gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|widget| widget.downcast::<gtk::Window>().ok())
    {
        if window.title().as_deref() == Some(title)
            && window.transient_for().as_ref() == Some(parent.upcast_ref())
        {
            window.present();
            return;
        }
    }
    let dialog = gtk::Window::builder()
        .title(title)
        .transient_for(parent)
        .destroy_with_parent(true)
        .default_width(880)
        .default_height(600)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 10);
    content.add_css_class("mods-content");
    dialog.add_css_class("app-shell");
    dialog.add_css_class("mods-shell");
    crate::set_project_theme(&dialog, project == "rodina");
    let header = crate::dialog_header(&dialog, "Закрыть модификации");
    dialog.set_titlebar(Some(&header));
    let status = gtk::Label::new(Some("Загрузка каталога…"));
    status.set_wrap(true);
    status.connect_label_notify(|label| label.set_visible(!label.label().is_empty()));
    status.add_css_class("secondary-text");
    status.set_xalign(0.0);
    let list = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .min_children_per_line(1)
        .max_children_per_line(3)
        .row_spacing(22)
        .column_spacing(20)
        .homogeneous(true)
        .valign(gtk::Align::Start)
        .build();
    list.add_css_class("mod-grid");
    let scroll = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .child(&list)
        .build();
    let folder = gtk::Button::from_icon_name("folder-open-symbolic");
    folder.set_tooltip_text(Some("Открыть папку сборки"));
    let folder_action = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    folder_action.add_css_class("window-actions");
    folder_action.append(&folder);
    header.pack_start(&folder_action);
    folder.connect_clicked({
        let status = status.clone();
        let directory = directory.clone();
        move |_| crate::open_path(&directory, &status)
    });
    let catalog_page = gtk::Box::new(gtk::Orientation::Vertical, 10);
    catalog_page.append(&status);
    catalog_page.append(&scroll);
    let unofficial = if project == "arizona" {
        let pages = gtk::Stack::new();
        pages.set_vexpand(true);
        pages.add_titled(&catalog_page, Some("catalog"), "Каталог");
        let (page, state) = arzmarket_page(&directory);
        pages.add_titled(&page, Some("community"), "Неофициальные");
        let tabs = gtk::StackSwitcher::new();
        tabs.set_stack(Some(&pages));
        tabs.add_css_class("project-tabs");
        tabs.add_css_class("dialog-tabs");
        content.append(&tabs);
        content.append(&pages);
        Some(state)
    } else {
        content.append(&catalog_page);
        None
    };
    dialog.set_child(Some(&content));
    dialog.present();

    let status = status.downgrade();
    let list = list.downgrade();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let Ok(mut process) = Command::new("python3")
            .args([
                "-I",
                "-c",
                concat!(
                    include_str!("../vendor/image-cache.py"),
                    "\n",
                    include_str!("../vendor/game-download.py"),
                    "\n",
                    include_str!("../vendor/game-mods.py"),
                    "\n",
                    include_str!("../vendor/official-content.py")
                ),
                "mods",
                project,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            return;
        };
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

    let mut cards = Vec::<ModCard>::new();
    let mut loaders = installed_loaders(&directory);
    if let Some(card) = &unofficial {
        card.refresh_action(loaders);
    }
    let mut next_loader_check = std::time::Instant::now();
    let mut finished = false;
    let mut catalog_ready = false;
    let mut rendered_covers = 0;
    glib::timeout_add_local(Duration::from_millis(100), move || {
        let (Some(status), Some(list)) = (status.upgrade(), list.upgrade()) else {
            return glib::ControlFlow::Break;
        };
        if std::time::Instant::now() >= next_loader_check {
            next_loader_check = std::time::Instant::now() + Duration::from_secs(2);
            let current = installed_loaders(&directory);
            if current != loaders {
                loaders = current;
                for card in cards.iter().chain(unofficial.iter()) {
                    card.refresh_action(loaders);
                }
            }
        }
        if finished {
            return glib::ControlFlow::Continue;
        }
        for _ in 0..24 {
            let line = match receiver.try_recv() {
                Ok(line) => line,
                Err(std::sync::mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if !catalog_ready {
                        status.set_text("Каталог модификаций недоступен.");
                    }
                    finished = true;
                    for card in &mut cards {
                        if card.requires.is_none() {
                            card.requires = Some(0);
                            card.refresh_action(loaders);
                        }
                    }
                    return glib::ControlFlow::Continue;
                }
            };
            if matches!(line.as_str(), "catalog-ready" | "catalog-cached") {
                catalog_ready = true;
                status.set_text(if cards.is_empty() {
                    "Для этого проекта нет доступных модификаций."
                } else if line == "catalog-cached" {
                    "Показан сохранённый каталог. Сервер каталога недоступен."
                } else {
                    ""
                });
            } else if let Some((id, title, author, description)) =
                line.strip_prefix("mod\t").and_then(|line| {
                    let mut fields = line.splitn(4, '\t');
                    Some((
                        fields.next()?,
                        fields.next()?,
                        fields.next()?,
                        fields.next()?,
                    ))
                })
            {
                let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
                card.add_css_class("mod-card");
                let cover = gtk::Picture::new();
                cover.set_content_fit(gtk::ContentFit::Cover);

                let thumbnail = gtk::Overlay::new();
                let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
                frame.set_size_request(180, 132);
                let placeholder = gtk::Image::from_icon_name("image-x-generic-symbolic");
                placeholder.set_pixel_size(28);
                placeholder.set_vexpand(true);
                placeholder.set_valign(gtk::Align::Center);
                frame.append(&placeholder);
                thumbnail.set_child(Some(&frame));
                thumbnail.add_css_class("mod-thumbnail");
                thumbnail.set_overflow(gtk::Overflow::Hidden);
                thumbnail.set_valign(gtk::Align::Center);
                thumbnail.add_overlay(&cover);
                card.append(&thumbnail);

                let body = gtk::Box::new(gtk::Orientation::Vertical, 4);
                body.set_hexpand(true);
                body.set_vexpand(true);
                let title = gtk::Label::new(Some(title));
                title.add_css_class("heading");
                title.set_xalign(0.0);
                title.set_wrap(true);
                title.set_lines(2);
                title.set_ellipsize(gtk::pango::EllipsizeMode::End);
                title.set_max_width_chars(23);
                body.append(&title);
                if !author.is_empty() {
                    let author = gtk::Label::new(Some(&format!("Автор · {author}")));
                    author.add_css_class("secondary-text");
                    author.set_xalign(0.0);
                    author.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    author.set_max_width_chars(25);
                    body.append(&author);
                }
                if !description.is_empty() {
                    let description = gtk::Label::new(Some(description));
                    description.add_css_class("secondary-text");
                    description.set_xalign(0.0);
                    description.set_wrap(true);
                    description.set_lines(3);
                    description.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    description.set_max_width_chars(25);
                    body.append(&description);
                }
                card.append(&body);
                let action = mod_button(project, &directory, id, &status, false);
                action.set_halign(gtk::Align::Start);
                let record = directory.join(".arizona-mods").join(format!("mod-{id}"));
                if !record.is_dir() {
                    action.set_label("Проверка…");
                    action.set_sensitive(false);
                }
                cards.push(ModCard {
                    picture: cover.downgrade(),
                    button: action.downgrade(),
                    record,
                    requires: None,
                    auto_cleanup: false,
                    requirements_hint: None,
                    cleanup_confirm: None,
                });
                card.append(&action);
                list.insert(&card, -1);
            } else if let Some((index, requirements)) = line
                .strip_prefix("requires\t")
                .and_then(|line| line.split_once('\t'))
            {
                if let Some(card) = index
                    .parse::<usize>()
                    .ok()
                    .and_then(|index| cards.get_mut(index))
                {
                    card.requires = Some(
                        u8::from(requirements.split(',').any(|name| name == "modloader"))
                            | (u8::from(requirements.split(',').any(|name| name == "moonloader"))
                                << 1),
                    );
                    card.refresh_action(loaders);
                }
            } else if let Some((available, cached)) = line
                .strip_prefix("covers-ready\t")
                .and_then(|line| line.split_once('\t'))
            {
                if rendered_covers == 0 && !cards.is_empty() {
                    let message = if available == "0" {
                        "В каталоге нет ссылок на обложки."
                    } else if cached == "0" {
                        "Сервер обложек недоступен."
                    } else {
                        "GTK не удалось прочитать обложки."
                    };
                    status.set_text(message);
                }
            } else if let Some((index, path)) = line
                .strip_prefix("cover\t")
                .and_then(|line| line.split_once('\t'))
            {
                let picture = index
                    .parse::<usize>()
                    .ok()
                    .and_then(|index| cards.get(index))
                    .and_then(|card| card.picture.upgrade());
                if let Some(picture) = picture {
                    if let Ok(texture) = gtk::gdk::Texture::from_filename(path) {
                        picture.set_paintable(Some(&texture));
                        rendered_covers += 1;
                    }
                }
            }
        }
        glib::ControlFlow::Continue
    });
}
