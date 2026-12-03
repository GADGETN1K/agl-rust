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

fn mod_button(
    project: &'static str,
    directory: &std::path::Path,
    id: &str,
    status: &gtk::Label,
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
                "Проверяю мод и его зависимости…"
            });
        }

        let (sender, receiver) = std::sync::mpsc::channel();
        let directory = directory.clone();
        let id = id.clone();
        std::thread::spawn(move || {
            let result = Command::new("python3")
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
                .output()
                .map_err(|error| error.to_string())
                .and_then(|output| {
                    if output.status.success() {
                        Ok(())
                    } else {
                        let errors = String::from_utf8_lossy(&output.stderr);
                        Err(errors
                            .lines()
                            .last()
                            .unwrap_or("Операция завершилась с ошибкой.")
                            .to_owned())
                    }
                });
            let _ = sender.send(result);
        });
        let button = button.downgrade();
        let record = record.clone();
        let status = status.clone();
        glib::timeout_add_local(Duration::from_millis(150), move || {
            let message = match receiver.try_recv() {
                Ok(Ok(())) if removing => "Мод удалён.".into(),
                Ok(Ok(())) => "Мод установлен.".into(),
                Ok(Err(error)) => error,
                Err(std::sync::mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => "Операция прервана.".into(),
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

pub fn show_mods(parent: &gtk::ApplicationWindow, project: &'static str) {
    let Some(directory) = crate::launch::installed_game(project) else {
        return;
    };
    let title = if project == "rodina" {
        "Модификации · Родина"
    } else {
        "Модификации · Arizona"
    };
    let dialog = gtk::Window::builder()
        .title(title)
        .transient_for(parent)
        .modal(true)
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
    content.append(&status);
    content.append(&scroll);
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

    let mut pictures = Vec::<gtk::glib::WeakRef<gtk::Picture>>::new();
    let mut catalog_ready = false;
    let mut rendered_covers = 0;
    glib::timeout_add_local(Duration::from_millis(100), move || {
        let (Some(status), Some(list)) = (status.upgrade(), list.upgrade()) else {
            return glib::ControlFlow::Break;
        };
        for _ in 0..24 {
            let line = match receiver.try_recv() {
                Ok(line) => line,
                Err(std::sync::mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if !catalog_ready {
                        status.set_text("Каталог модификаций недоступен.");
                    }
                    return glib::ControlFlow::Break;
                }
            };
            if line == "catalog-ready" {
                catalog_ready = true;
                status.set_text(if pictures.is_empty() {
                    "Для этого проекта нет доступных модификаций."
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
                thumbnail.set_child(Some(&frame));
                thumbnail.add_css_class("mod-thumbnail");
                thumbnail.set_overflow(gtk::Overflow::Hidden);
                thumbnail.set_valign(gtk::Align::Center);
                thumbnail.add_overlay(&cover);
                card.append(&thumbnail);
                pictures.push(cover.downgrade());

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
                let action = mod_button(project, &directory, id, &status);
                action.set_halign(gtk::Align::Start);
                card.append(&action);
                list.insert(&card, -1);
            } else if let Some((available, cached)) = line
                .strip_prefix("covers-ready\t")
                .and_then(|line| line.split_once('\t'))
            {
                if rendered_covers == 0 && !pictures.is_empty() {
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
                    .and_then(|index| pictures.get(index))
                    .and_then(gtk::glib::WeakRef::upgrade);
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
