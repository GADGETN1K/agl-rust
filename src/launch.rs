use serde::{Deserialize, Serialize};
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Runner {
    Wine,
    #[default]
    #[serde(alias = "winello", alias = "script")]
    Proton,
}

pub const GAME_FLAGS: [(&str, &str); 6] = [
    ("Новые текстуры", "-trees_new"),
    ("Новая авторизация", "-auth_cef_enable"),
    ("Оптимизация интерфейсов", "-cef_dirty_rects"),
    ("Предзагрузка", "-ldo"),
    ("Широкий экран", "-widescreen"),
    ("Слабый ПК", "-t"),
];

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub runner: Runner,
    pub wine: String,
    pub proton: String,
    pub gamemode: bool,
    pub mangohud: bool,
    pub disable_wayland: bool,
    pub fps_limit: u32,
    pub games_root: String,
    pub arizona_root: String,
    pub rodina_root: String,
    pub prefix_override: String,
    pub discord_bridge: bool,
    pub auto_cleanup: bool,
    pub debug_wine: bool,
    pub nickname: String,
    pub server: String,
    pub rodina_server: String,
    pub rodina: bool,
    pub arizona_flags: Vec<String>,
    pub rodina_flags: Vec<String>,
}

fn xdg_dir(variable: &str, fallback: &str) -> PathBuf {
    env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("HOME").expect("HOME is unset")).join(fallback)
        })
        .join("arizona-linux-launcher")
}

pub fn cache_dir() -> PathBuf {
    xdg_dir("XDG_CACHE_HOME", ".cache")
}

pub fn config_path() -> PathBuf {
    xdg_dir("XDG_CONFIG_HOME", ".config").join("settings.toml")
}

pub fn log_path() -> PathBuf {
    xdg_dir("XDG_STATE_HOME", ".local/state").join("launcher.log")
}

pub fn local_versions(proton: bool) -> Vec<PathBuf> {
    let home = PathBuf::from(env::var_os("HOME").unwrap_or_default());
    let data = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".local/share"));
    let directories = if proton {
        vec![
            PathBuf::from("/usr/share/steam/compatibilitytools.d"),
            home.join(".steam/root/compatibilitytools.d"),
            data.join("Steam/compatibilitytools.d"),
            data.join("umu/compatibilitytools.d"),
        ]
    } else {
        vec![PathBuf::from("/opt"), data.join("lutris/runners/wine")]
    };
    let mut versions = Vec::new();
    for dir in directories {
        for entry in fs::read_dir(dir)
            .into_iter()
            .flatten()
            .filter_map(std::result::Result::ok)
        {
            let path = entry.path();
            let candidate = if proton {
                path.clone()
            } else {
                path.join("bin/wine")
            };
            let executable = if proton {
                candidate.join("proton")
            } else {
                candidate.clone()
            };
            if executable.is_file() {
                let candidate = candidate.canonicalize().unwrap_or(candidate);
                if !versions.contains(&candidate) {
                    versions.push(candidate);
                }
            }
        }
    }
    versions.sort();
    versions
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UpdateState {
    Checking,
    Current,
    Available,
    Unavailable,
}

fn graphics_variant(flags: &[String]) -> &'static str {
    if flags.iter().any(|flag| flag == "-trees_new") {
        "future"
    } else {
        "default"
    }
}

pub fn check_update(project: &str, directory: &Path, flags: &[String]) -> UpdateState {
    let mut command = Command::new("python3");
    command
        .args([
            "-I",
            "-c",
            include_str!("../vendor/game-download.py"),
            "--check",
            project,
        ])
        .arg(directory)
        .arg(graphics_variant(flags))
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    if let Ok(log) = open_log() {
        command.stderr(Stdio::from(log));
    }
    let Ok(mut child) = command.spawn() else {
        return UpdateState::Unavailable;
    };
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return match status.code() {
                    Some(0) => UpdateState::Current,
                    Some(10) => UpdateState::Available,
                    _ => UpdateState::Unavailable,
                };
            }
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            _ => break,
        }
    }
    let _ = child.kill();
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    if let Ok(mut log) = open_log() {
        let _ = writeln!(
            log,
            "Проверка обновлений {project} не завершилась за 5 минут."
        );
    }
    UpdateState::Unavailable
}

impl Settings {
    pub fn load() -> Result<Self> {
        match fs::read_to_string(config_path()) {
            Ok(content) => {
                let mut settings: Self = toml::from_str(&content)?;
                if !settings.games_root.is_empty() {
                    if settings.arizona_root.is_empty() {
                        settings.arizona_root.clone_from(&settings.games_root);
                    }
                    if settings.rodina_root.is_empty() {
                        settings.rodina_root.clone_from(&settings.games_root);
                    }
                    settings.games_root.clear();
                }
                Ok(settings)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    fn game_root(&self, project: &str) -> &str {
        if project == "rodina" {
            self.rodina_root.trim()
        } else {
            self.arizona_root.trim()
        }
    }

    pub fn prefix_directory(&self) -> PathBuf {
        let custom = Path::new(&self.prefix_override);
        if custom.is_absolute() {
            custom.to_owned()
        } else {
            original_prefix()
        }
    }

    pub fn relocate_prefix(&mut self, old: &Path, new: &Path) -> Result<()> {
        self.prefix_override = new
            .to_str()
            .ok_or("Путь к префиксу должен быть в UTF-8.")?
            .into();
        for path in [&mut self.arizona_root, &mut self.rodina_root] {
            if let Ok(relative) = Path::new(path).strip_prefix(old) {
                *path = new
                    .join(relative)
                    .to_str()
                    .ok_or("Путь к сборке должен быть в UTF-8.")?
                    .into();
            }
        }
        Ok(())
    }

    pub fn has_saved_game_root(&self, project: &str) -> bool {
        Path::new(self.game_root(project)).is_absolute()
    }

    pub fn game_directory(&self, project: &str) -> PathBuf {
        let root = Path::new(self.game_root(project));
        if root.is_absolute() {
            root.join(project)
        } else {
            auto_game_directory(project, &self.prefix_directory())
        }
    }

    pub fn installed_game(&self, project: &str) -> Option<PathBuf> {
        installed_at(self.game_directory(project))
    }

    fn validate_games_root(&self) -> Result<()> {
        let root = self.game_root(if self.rodina { "rodina" } else { "arizona" });
        if root.is_empty() {
            return Ok(());
        }
        let path = Path::new(root);
        if !path.is_absolute() {
            return Err("Укажи абсолютный путь к папке сборок.".into());
        }
        if !path.is_dir() {
            return Err("Папка сборок недоступна. Проверь, подключён ли диск.".into());
        }
        Ok(())
    }

    pub fn save(&self) -> Result<()> {
        self.validate_games_root()?;
        let path = config_path();
        fs::create_dir_all(path.parent().unwrap())?;
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        let data = toml::to_string(self)?;
        fs::write(&temp, data)?;
        fs::rename(temp, path)?;
        Ok(())
    }

    fn runner_command(&self) -> Result<Command> {
        let mut command = winello_command()?;
        if !self.prefix_override.is_empty() {
            command.env("ARIZONA_GUI_PREFIX", self.prefix_directory());
        }
        command.env(
            "ARIZONA_GUI_DISCORD_BRIDGE",
            if self.discord_bridge { "1" } else { "0" },
        );
        match self.runner {
            Runner::Proton => {
                command.env("ARIZONA_GUI_RUNNER", "umu");
                if !self.proton.is_empty() {
                    let proton = Path::new(&self.proton);
                    if self.proton != "GE-Proton"
                        && (!proton.is_absolute() || !proton.join("proton").is_file())
                    {
                        return Err("Выбери папку Proton, в которой есть файл proton.".into());
                    }
                    command.env("ARIZONA_GUI_PROTON", &self.proton);
                }
            }
            Runner::Wine => {
                command.env("ARIZONA_GUI_RUNNER", "wine");
                if !self.wine.is_empty() {
                    let wine = Path::new(&self.wine);
                    if !wine.is_absolute() || !wine.is_file() {
                        return Err("Выбери существующий исполняемый файл Wine.".into());
                    }
                    command.env("ARIZONA_GUI_WINE", wine);
                }
            }
        }
        command
            .env(
                "ARIZONA_GUI_GAMEMODE",
                if self.gamemode { "1" } else { "0" },
            )
            .env(
                "ARIZONA_GUI_MANGOHUD",
                if self.mangohud { "1" } else { "0" },
            )
            .env(
                "ARIZONA_GUI_WAYLAND",
                if self.disable_wayland { "0" } else { "auto" },
            )
            .env("ARIZONA_GUI_FPS", self.fps_limit.to_string());
        Ok(command)
    }

    pub fn spawn_components(&self) -> Result<Child> {
        if !self.prefix_directory().is_dir() {
            return Err("Сначала выбери диск для игры, чтобы создать Wine-префикс.".into());
        }
        let mut command = self.runner_command()?;
        command.arg("--gui-components");
        spawn_logged(command, "Установка компонентов Wine")
    }

    pub fn spawn(&self, install: bool, reset_wine: bool) -> Result<Child> {
        self.validate_games_root()?;
        let project = if self.rodina { "rodina" } else { "arizona" };
        let flags = if self.rodina {
            &self.rodina_flags
        } else {
            &self.arizona_flags
        };
        if !self.prefix_override.is_empty() && !self.prefix_directory().is_dir() {
            return Err("Папка Wine-префикса недоступна. Проверь диск.".into());
        }
        let directory = self.game_directory(project);
        if install {
            let variant = graphics_variant(flags);
            let mut command = Command::new("python3");
            command.args([
                "-I",
                "-c",
                concat!(
                    include_str!("../vendor/game-download.py"),
                    "\n",
                    include_str!("../vendor/game-mods.py")
                ),
            ]);
            if self.auto_cleanup && project == "arizona" {
                command.arg("--clean-update");
            }
            command.arg(project).arg(&directory).arg(variant);
            return spawn_logged(command, "Загрузка игровых файлов");
        }
        let mut command = self.runner_command()?;
        if reset_wine {
            command.env("ARIZONA_RESET_WINE", "1");
        }
        if self.debug_wine {
            command.env("WINEDEBUG", "warn+all,+seh");
        }
        let server = if self.rodina {
            &self.rodina_server
        } else {
            &self.server
        };
        command.env("ARIZONA_GUI_GAME_DIR", directory);
        let (host, port) = server.trim().rsplit_once(':').ok_or("Выбери сервер.")?;
        if host.is_empty()
            || !host
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-')
            || port
                .parse::<u16>()
                .ok()
                .filter(|&value| value != 0)
                .is_none()
        {
            return Err("Проверь адрес и порт сервера.".into());
        }
        let nickname = self.nickname.trim();
        if nickname.is_empty()
            || nickname
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        {
            return Err("Укажи игровой ник без пробелов.".into());
        }
        command.args(["--gui-game", project, nickname, host, port]);
        command.args(GAME_FLAGS.iter().filter_map(|&(_, flag)| {
            flags
                .iter()
                .any(|selected| selected == flag)
                .then_some(flag)
        }));
        spawn_logged(command, "Arizona")
    }
}

fn winello_command() -> Result<Command> {
    let source = include_bytes!("../vendor/arizona-winello.sh");
    let dir = cache_dir();
    fs::create_dir_all(&dir)?;
    let script = dir.join("arizona-winello.sh");
    if fs::read(&script).ok().as_deref() != Some(source.as_slice()) {
        let temp = script.with_extension(format!("{}.tmp", std::process::id()));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o700)
            .open(&temp)?;
        let result = file
            .write_all(source)
            .and_then(|_| fs::rename(&temp, &script));
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result?;
    }
    let mut command = Command::new("bash");
    command.arg(script).env("ARIZONA_GUI", "1");
    Ok(command)
}

pub fn winello_config_path() -> PathBuf {
    env::var_os("XDG_DATA_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("HOME").expect("HOME is unset")).join(".local/share")
        })
        .join("arizona-winello/config.cfg")
}

fn spawn_logged(mut command: Command, target: &str) -> Result<Child> {
    let mut log = open_log()?;
    writeln!(
        log,
        "\n=== {:?} | {target} ===",
        std::time::SystemTime::now()
    )?;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::from(log.try_clone()?))
        .stderr(Stdio::from(log));
    command.spawn().map_err(|error| {
        format!("Не удалось запустить {:?}: {error}", command.get_program()).into()
    })
}

fn open_log() -> std::io::Result<File> {
    let path = log_path();
    fs::create_dir_all(path.parent().unwrap())?;
    OpenOptions::new().create(true).append(true).open(path)
}

pub fn winello_progress(run_start: u64) -> Option<(String, Option<f64>)> {
    let mut log = File::open(log_path()).ok()?;
    let end = log.metadata().ok()?.len();
    let start = run_start.max(end.saturating_sub(32 * 1024));
    if start >= end {
        return None;
    }
    log.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    log.take(end - start).read_to_end(&mut bytes).ok()?;
    let tail = String::from_utf8_lossy(&bytes);
    let mut percentage = None;
    for line in tail.split(['\r', '\n']).rev() {
        if let Some((stage, fraction)) = line
            .strip_prefix("ARIZONA_PROGRESS\t")
            .and_then(|line| line.split_once('\t'))
        {
            let fraction = fraction
                .parse::<f64>()
                .ok()
                .filter(|value| (0.0..=1.0).contains(value));
            let message = if let Some(value) =
                fraction.filter(|_| stage.starts_with("Загрузка игровых файлов"))
            {
                format!("{stage} · {:.2}%", value * 100.0)
            } else {
                stage.to_owned()
            };
            return Some((message, fraction));
        }

        let stage = if line.contains("Запускаю игровой клиент") {
            "Запуск игрового клиента"
        } else if line.contains("Запускаю Arizona Games Launcher") {
            "Запуск Arizona Games Launcher"
        } else if line.contains("Тихо ставлю лаунчер") {
            "Установка Arizona Games Launcher"
        } else if line.contains("Ставлю шрифты и рантаймы") {
            "Установка шрифтов и библиотек"
        } else if line.contains("Создаю префикс") || line.contains("Запускаю wineboot")
        {
            "Подготовка префикса Proton"
        } else if line.contains("Качаю установщик") {
            return Some(match percentage {
                Some(value) => (
                    format!("Загрузка установщика · {value:.0}%"),
                    Some(value / 100.0),
                ),
                None => ("Загрузка установщика".into(), None),
            });
        } else {
            if percentage.is_none() {
                percentage = line
                    .trim()
                    .strip_suffix('%')
                    .and_then(|value| value.split_ascii_whitespace().last())
                    .and_then(|value| value.trim_start_matches('#').parse::<f64>().ok())
                    .filter(|value| (0.0..=100.0).contains(value));
            }
            continue;
        };
        return Some((stage.into(), None));
    }
    None
}

fn recent_launch_log(run_start: u64) -> Option<String> {
    let mut log = File::open(log_path()).ok()?;
    let end = log.metadata().ok()?.len();
    let start = run_start.max(end.saturating_sub(8192));
    log.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    log.take(end.checked_sub(start)?)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

pub fn download_error(run_start: u64) -> Option<String> {
    recent_launch_log(run_start)?
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("ARIZONA_DOWNLOAD_ERROR\t"))
        .map(str::to_owned)
}

pub fn wine_version_mismatch(run_start: u64) -> bool {
    recent_launch_log(run_start).is_some_and(|log| {
        log.lines()
            .any(|line| line.contains("wine client error") && line.contains("version mismatch"))
    })
}

pub struct GameExitLog {
    path: PathBuf,
    before: Option<fs::Metadata>,
    started: std::time::SystemTime,
}

impl GameExitLog {
    pub fn capture(directory: &Path) -> Self {
        let path = directory.join("logs/!GAMELOG.log");
        Self {
            before: fs::metadata(&path).ok(),
            started: std::time::SystemTime::now(),
            path,
        }
    }

    pub fn clean_exit(&self) -> bool {
        self.exit_code() == Some(0)
    }

    fn exit_code(&self) -> Option<i32> {
        let mut file = File::open(&self.path).ok()?;
        let metadata = file.metadata().ok()?;
        if metadata.modified().ok()? < self.started {
            return None;
        }
        let length = metadata.len();
        let same_file = self
            .before
            .as_ref()
            .filter(|before| before.dev() == metadata.dev() && before.ino() == metadata.ino());
        let start = match same_file {
            Some(before) if before.len() <= length => before.len(),
            _ => 0,
        }
        .max(length.saturating_sub(32 * 1024));
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut bytes = Vec::new();
        file.take(length.checked_sub(start)?)
            .read_to_end(&mut bytes)
            .ok()?;
        String::from_utf8_lossy(&bytes)
            .lines()
            .rev()
            .find_map(|line| line.split_once("ExitProcess intercepted, exit code "))
            .and_then(|(_, code)| code.trim().parse().ok())
    }
}

pub fn game_directory(project: &str) -> PathBuf {
    Settings::load().unwrap_or_default().game_directory(project)
}

fn winello_value(config: &str, key: &str) -> Option<PathBuf> {
    config.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        let value = value.strip_prefix('"')?.strip_suffix('"')?;
        (name == key && !value.is_empty()).then(|| PathBuf::from(value))
    })
}

fn original_prefix() -> PathBuf {
    let path = winello_config_path();
    let config = fs::read_to_string(&path).unwrap_or_default();
    winello_value(&config, "WINEPREFIX").unwrap_or_else(|| path.with_file_name("prefix"))
}

fn auto_game_directory(project: &str, prefix: &Path) -> PathBuf {
    let bundled = prefix.join("agl-games").join(project);
    if bundled.is_dir() {
        return bundled;
    }
    let path = winello_config_path();
    let config = fs::read_to_string(&path).unwrap_or_default();
    let managed = path.with_file_name("games").join(project);
    if managed.is_dir() {
        return managed;
    }
    let from_launcher = |exe: PathBuf| {
        if exe.is_absolute() && exe.is_file() {
            exe.parent()
                .map(|directory| directory.join("bin").join(project))
        } else {
            None
        }
    };
    if let Some(exe) = winello_value(&config, "LAUNCHER_EXE") {
        let original =
            winello_value(&config, "WINEPREFIX").unwrap_or_else(|| path.with_file_name("prefix"));
        let exe = exe
            .strip_prefix(&original)
            .map(|path| prefix.join(path))
            .unwrap_or(exe);
        if let Some(game) = from_launcher(exe) {
            return game;
        }
    }
    fs::read_dir(prefix.join("drive_c/users"))
        .into_iter()
        .flatten()
        .filter_map(std::result::Result::ok)
        .find_map(|profile| {
            from_launcher(
                profile.path().join(
                    "AppData/Local/Programs/Arizona Games Launcher/Arizona Games Launcher.exe",
                ),
            )
        })
        .unwrap_or(bundled)
}

pub fn installed_game(project: &str) -> Option<PathBuf> {
    installed_at(game_directory(project))
}

fn installed_at(directory: PathBuf) -> Option<PathBuf> {
    let executable = ["enb.exe", "gta-sa.exe", "gtasa.exe", "gta_sa.exe"]
        .iter()
        .any(|name| directory.join(name).is_file());
    (executable
        && directory.join("data/gta.dat").is_file()
        && !directory.join(".arizona-updating").exists())
    .then_some(directory)
}
