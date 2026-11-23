//! Horizon NX2 setup: signs in with Microsoft (to confirm the account owns Minecraft: Java
//! Edition), downloads Minecraft's files from Mojang, prepares them with Horizon's own tool,
//! packs them for the console and writes them to the SD card or a folder.
#![windows_subsystem = "windows"]
mod hzpak;
mod mojang;
mod msa;

use eframe::egui;
use serde_json::json;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};

const VERSION: &str = "26.3";
const NO_WINDOW: u32 = 0x0800_0000;
const STEPS: [&str; 5] = [
    "Sign in with Microsoft",
    "Download Minecraft from Mojang",
    "Prepare the game's data",
    "Pack it for the console",
    "Copy to the SD card",
];

fn hidden(command: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    command.creation_flags(NO_WINDOW)
}

/// Where the finished files go.
#[derive(Clone, PartialEq)]
enum Target {
    Card(PathBuf),
    FolderOnly,
}

#[derive(Clone)]
struct Options {
    target: Target,
    save_login: bool,
    skip_login: bool,
    work: PathBuf,
}

enum Event {
    Step(usize),
    Detail(String),
    Bar(f32),
    Code { uri: String, code: String },
    Signed(String),
    Done { folder: PathBuf, copied: bool },
    Fail(String),
}

struct Out {
    tx: Sender<Event>,
    ctx: egui::Context,
}

impl Out {
    fn send(&self, e: Event) {
        let _ = self.tx.send(e);
        self.ctx.request_repaint();
    }
    fn detail(&self, s: impl Into<String>) {
        self.send(Event::Detail(s.into()));
    }
}

fn run_tool(exe: &Path, args: &[String], out: &Out) -> Result<(), String> {
    let mut command = Command::new(exe);
    command.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    hidden(&mut command);
    let mut child = command.spawn().map_err(|e| format!("{}: {e}", exe.display()))?;
    let stdout = child.stdout.take().ok_or("no output")?;
    let stderr = child.stderr.take().ok_or("no output")?;
    let errors = std::thread::spawn(move || {
        BufReader::new(stderr).lines().map_while(Result::ok).collect::<Vec<_>>()
    });
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        if !line.trim().is_empty() && !line.trim_start().starts_with('{') {
            out.detail(line.trim());
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let errors = errors.join().unwrap_or_default();
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "{} failed ({status}):\n{}",
            exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            errors.join("\n")
        ))
    }
}

fn copy_tree(src: &Path, dst: &Path, count: &mut usize) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let target = dst.join(entry.file_name());
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            copy_tree(&entry.path(), &target, count)?;
        } else {
            fs::copy(entry.path(), &target).map_err(|e| format!("{}: {e}", target.display()))?;
            *count += 1;
        }
    }
    Ok(())
}

fn sd_cards() -> Vec<PathBuf> {
    (b'D'..=b'Z')
        .map(|letter| PathBuf::from(format!("{}:\\", letter as char)))
        .filter(|root| root.join("switch").is_dir())
        .collect()
}

/// The tools and the game file are inside this program; they are unpacked once.
static PAYLOAD: &[u8] = include_bytes!("../payload.zip");

fn unpack_tools(work: &Path) -> Result<PathBuf, String> {
    let dir = work.join("tools");
    let marker = dir.join(".ready");
    let id = PAYLOAD.len().to_string();
    if fs::read_to_string(&marker).ok().as_deref() == Some(id.as_str()) {
        return Ok(dir);
    }
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(PAYLOAD)).map_err(|e| e.to_string())?;
    zip.extract(&dir).map_err(|e| format!("could not unpack the tools: {e}"))?;
    fs::write(&marker, id).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn pipeline(opts: &Options, out: &Out) -> Result<(PathBuf, bool), String> {
    let work = &opts.work;
    fs::create_dir_all(work).map_err(|e| format!("{}: {e}", work.display()))?;

    // 1. Sign in.
    out.send(Event::Step(0));
    let mut account = None;
    if !opts.skip_login {
        let code = msa::device_code()?;
        let _ = hidden(Command::new("cmd").args(["/C", "start", "", &code.verification_uri])).status();
        out.send(Event::Code { uri: code.verification_uri.clone(), code: code.user_code.clone() });
        let tokens = msa::wait_for_sign_in(&code)?;
        out.detail("Checking your Minecraft account...");
        let minecraft = msa::minecraft_login(&tokens.access)?;
        if !msa::owns_game(&minecraft.token)? {
            return Err("This Microsoft account does not own Minecraft: Java Edition.".into());
        }
        let (name, uuid) = msa::profile(&minecraft.token)?
            .ok_or("This account has no Minecraft profile yet. Start Minecraft once on a computer first.")?;
        out.send(Event::Signed(name.clone()));
        account = Some(json!({
            "name": name,
            "uuid": uuid,
            "xuid": minecraft.xuid,
            "refresh_token": tokens.refresh,
            "minecraft_token": minecraft.token,
            "expires_at": minecraft.expires_at,
        }));
    }

    // 2. Download.
    out.send(Event::Step(1));
    out.send(Event::Bar(0.0));
    let install = mojang::install(
        work,
        VERSION,
        &|s| out.detail(s),
        &|label, done, total| {
            out.detail(format!("{label}: {done} of {total}"));
            out.send(Event::Bar(if total == 0 { 1.0 } else { done as f32 / total as f32 }));
        },
    )?;

    // 3. Prepare.
    out.send(Event::Step(2));
    out.detail("Unpacking the tools");
    let exe_dir = &unpack_tools(work)?;
    let prepare = exe_dir.join("horizon-prepare.exe");
    let prepared = work.join("prepared");
    let s = |p: &Path| p.to_string_lossy().into_owned();
    let common = |extra: &[&str]| -> Vec<String> {
        let mut v: Vec<String> = extra.iter().map(|a| a.to_string()).collect();
        v.extend([
            "--root".into(),
            s(exe_dir),
            "--minecraft-dir".into(),
            s(&install.minecraft_dir),
            "--output".into(),
            s(&prepared),
        ]);
        v
    };
    let mut first = common(&["--prepare"]);
    first.extend([
        "--server-jar".into(),
        s(&install.server_jar),
        "--java-home".into(),
        s(&install.java_home),
    ]);
    out.send(Event::Bar(0.0));
    run_tool(&prepare, &first, out)?;
    for (i, step) in ["sounds", "panorama", "fonts", "packs", "languages"].iter().enumerate() {
        out.send(Event::Bar((i + 1) as f32 / 6.0));
        out.detail(format!("Preparing {step}"));
        run_tool(&prepare, &common(&[step]), out)?;
    }

    // 4. Pack.
    out.send(Event::Step(3));
    let card_files = work.join("sdcard");
    let horizon = card_files.join("switch").join("horizon");
    fs::create_dir_all(&horizon).map_err(|e| e.to_string())?;
    hzpak::build(&prepared, &horizon, &|n| out.detail(format!("{n} files packed")))?;
    let nro = exe_dir.join("horizon.nro");
    if nro.is_file() {
        fs::copy(&nro, horizon.join("horizon.nro")).map_err(|e| e.to_string())?;
    }
    fs::write(horizon.join("client.txt"), b"").map_err(|e| e.to_string())?;
    fs::write(
        horizon.join("env.txt"),
        "HORIZON_NX_THREAD_CORES=anycore
HORIZON_WORKER_THREADS=6
NAK_DEBUG=
",
    )
    .map_err(|e| e.to_string())?;
    if opts.save_login {
        if let Some(account) = &account {
            fs::write(horizon.join("account.json"), account.to_string()).map_err(|e| e.to_string())?;
        }
    }

    // 5. Copy.
    match &opts.target {
        Target::Card(root) => {
            out.send(Event::Step(4));
            out.detail(format!("Copying to {}", root.display()));
            let mut count = 0;
            copy_tree(&card_files.join("switch"), &root.join("switch"), &mut count)?;
            Ok((root.clone(), true))
        }
        Target::FolderOnly => Ok((card_files, false)),
    }
}

#[derive(PartialEq)]
enum Screen {
    Start,
    Running,
    Done,
    Failed,
}

struct App {
    screen: Screen,
    cards: Vec<PathBuf>,
    target: Target,
    save_login: bool,
    skip_login: bool,
    auto: bool,
    work: PathBuf,
    icon: Option<egui::TextureHandle>,
    rx: Option<Receiver<Event>>,
    step: usize,
    detail: String,
    bar: f32,
    code: Option<(String, String)>,
    who: Option<String>,
    folder: PathBuf,
    copied: bool,
    error: String,
}

impl App {
    fn new(args: &[String]) -> Self {
        let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
        let work = PathBuf::from(value("--work").unwrap_or_else(|| {
            std::env::var("LOCALAPPDATA")
                .map(|d| format!("{d}\\HorizonNX2Setup"))
                .unwrap_or_else(|_| "HorizonNX2Setup".into())
        }));
        let cards = sd_cards();
        let target = match value("--sd") {
            Some(p) if p.eq_ignore_ascii_case("none") => Target::FolderOnly,
            Some(p) => Target::Card(PathBuf::from(p)),
            None => cards.first().cloned().map_or(Target::FolderOnly, Target::Card),
        };
        App {
            screen: Screen::Start,
            cards,
            target,
            save_login: false,
            skip_login: args.iter().any(|a| a == "--skip-login"),
            auto: args.iter().any(|a| a == "--auto"),
            work,
            icon: None,
            rx: None,
            step: 0,
            detail: String::new(),
            bar: 0.0,
            code: None,
            who: None,
            folder: PathBuf::new(),
            copied: false,
            error: String::new(),
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let out = Out { tx, ctx: ctx.clone() };
        let opts = Options {
            target: self.target.clone(),
            save_login: self.save_login,
            skip_login: self.skip_login,
            work: self.work.clone(),
        };
        self.rx = Some(rx);
        self.screen = Screen::Running;
        self.step = 0;
        self.detail.clear();
        self.bar = 0.0;
        self.code = None;
        self.who = None;
        std::thread::spawn(move || match pipeline(&opts, &out) {
            Ok((folder, copied)) => out.send(Event::Done { folder, copied }),
            Err(e) => out.send(Event::Fail(e)),
        });
    }

    fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        while let Ok(event) = rx.try_recv() {
            match event {
                Event::Step(n) => {
                    self.step = n;
                    self.detail.clear();
                    self.bar = 0.0;
                    if n != 0 {
                        self.code = None;
                    }
                }
                Event::Detail(s) => self.detail = s,
                Event::Bar(f) => self.bar = f,
                Event::Code { uri, code } => self.code = Some((uri, code)),
                Event::Signed(name) => {
                    self.who = Some(name);
                    self.code = None;
                }
                Event::Done { folder, copied } => {
                    self.folder = folder;
                    self.copied = copied;
                    self.screen = Screen::Done;
                }
                Event::Fail(e) => {
                    self.error = e;
                    self.screen = Screen::Failed;
                }
            }
        }
    }
}

fn open_url(url: &str) {
    let _ = hidden(Command::new("cmd").args(["/C", "start", "", url])).status();
}

const BG: egui::Color32 = egui::Color32::from_rgb(0x11, 0x15, 0x1b);
const CARD: egui::Color32 = egui::Color32::from_rgb(0x1a, 0x20, 0x29);
const LINE: egui::Color32 = egui::Color32::from_rgb(0x2b, 0x34, 0x41);
const TEXT: egui::Color32 = egui::Color32::from_rgb(0xe9, 0xed, 0xf2);
const MUTED: egui::Color32 = egui::Color32::from_rgb(0x8d, 0x99, 0xab);
const ACCENT: egui::Color32 = egui::Color32::from_rgb(0x5f, 0xb5, 0x48);
const ACCENT_HI: egui::Color32 = egui::Color32::from_rgb(0x74, 0xcb, 0x5c);
const ON_ACCENT: egui::Color32 = egui::Color32::from_rgb(0x0c, 0x1a, 0x08);
const WARN: egui::Color32 = egui::Color32::from_rgb(0xe3, 0xb0, 0x45);
const ERR: egui::Color32 = egui::Color32::from_rgb(0xe8, 0x6a, 0x5f);

fn style(ctx: &egui::Context) {
    use egui::{FontFamily, FontId, TextStyle};
    let mut s = (*ctx.style()).clone();
    s.text_styles = [
        (TextStyle::Heading, FontId::new(30.0, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(16.0, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(16.0, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(13.5, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(16.0, FontFamily::Monospace)),
    ]
    .into();
    s.spacing.item_spacing = egui::vec2(10.0, 10.0);
    s.spacing.button_padding = egui::vec2(14.0, 8.0);
    s.spacing.interact_size.y = 34.0;
    let v = &mut s.visuals;
    v.dark_mode = true;
    v.panel_fill = BG;
    v.window_fill = CARD;
    v.override_text_color = Some(TEXT);
    v.hyperlink_color = ACCENT_HI;
    v.selection.bg_fill = ACCENT.gamma_multiply(0.5);
    let hover = egui::Color32::from_rgb(0x38, 0x43, 0x53);
    let down = egui::Color32::from_rgb(0x44, 0x50, 0x62);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = egui::CornerRadius::same(9);
    }
    v.widgets.inactive.bg_fill = LINE;
    v.widgets.inactive.weak_bg_fill = LINE;
    v.widgets.inactive.bg_stroke = egui::Stroke::NONE;
    v.widgets.hovered.bg_fill = hover;
    v.widgets.hovered.weak_bg_fill = hover;
    v.widgets.hovered.bg_stroke = egui::Stroke::NONE;
    v.widgets.active.bg_fill = down;
    v.widgets.active.weak_bg_fill = down;
    ctx.set_style(s);
}

fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(CARD)
        .stroke(egui::Stroke::new(1.0, LINE))
        .corner_radius(14)
        .inner_margin(egui::Margin::same(18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
    ui.add_space(4.0);
}

fn primary_button(ui: &mut egui::Ui, text: &str) -> bool {
    let size = egui::vec2(ui.available_width(), 52.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let fill = if response.is_pointer_button_down_on() {
        ACCENT.gamma_multiply(0.8)
    } else if response.hovered() {
        ACCENT_HI
    } else {
        ACCENT
    };
    ui.painter().rect_filled(rect, 12.0, fill);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(18.0),
        ON_ACCENT,
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.clicked()
}

fn small_button(ui: &mut egui::Ui, text: &str) -> bool {
    ui.add(egui::Button::new(text)).clicked()
}

/// A rounded bar; `None` is the sliding "working" bar for steps with no known progress.
fn bar(ui: &mut egui::Ui, fraction: Option<f32>) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 14.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 7.0, LINE);
    match fraction {
        Some(f) => {
            let mut r = rect;
            r.set_width((rect.width() * f.clamp(0.0, 1.0)).max(14.0));
            ui.painter().rect_filled(r, 7.0, ACCENT);
        }
        None => {
            let t = ui.input(|i| i.time) as f32;
            let w = rect.width() * 0.3;
            let x = rect.left() + ((t * 0.8) % 1.0) * (rect.width() + w) - w;
            let r = egui::Rect::from_min_max(
                egui::pos2(x.max(rect.left()), rect.top()),
                egui::pos2((x + w).min(rect.right()), rect.bottom()),
            );
            if r.width() > 0.0 {
                ui.painter().rect_filled(r, 7.0, ACCENT);
            }
            ui.ctx().request_repaint();
        }
    }
}

enum Mark {
    Done,
    Now,
    Waiting,
}

fn step_row(ui: &mut egui::Ui, mark: Mark, text: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::hover());
        let c = rect.center();
        let p = ui.painter();
        match mark {
            Mark::Done => {
                p.circle_filled(c, 12.0, ACCENT);
                let stroke = egui::Stroke::new(2.4, ON_ACCENT);
                p.line_segment([c + egui::vec2(-5.5, 0.5), c + egui::vec2(-1.5, 4.5)], stroke);
                p.line_segment([c + egui::vec2(-1.5, 4.5), c + egui::vec2(6.0, -4.5)], stroke);
            }
            Mark::Now => {
                p.circle_stroke(c, 11.0, egui::Stroke::new(2.4, ACCENT));
                let t = ui.input(|i| i.time) as f32 * 4.0;
                p.circle_filled(c + egui::vec2(t.cos(), t.sin()) * 11.0, 3.2, ACCENT_HI);
                ui.ctx().request_repaint();
            }
            Mark::Waiting => {
                p.circle_stroke(c, 11.0, egui::Stroke::new(2.0, LINE));
            }
        }
        let label = match mark {
            Mark::Done => egui::RichText::new(text).color(MUTED),
            Mark::Now => egui::RichText::new(text).strong().size(17.0),
            Mark::Waiting => egui::RichText::new(text).color(MUTED.gamma_multiply(0.6)),
        };
        ui.label(label);
    });
}

static ICON: &[u8] = include_bytes!("../icon.jpg");

fn icon_rgba() -> Option<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory_with_format(ICON, image::ImageFormat::Jpeg).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some((img.into_raw(), w, h))
}

fn header(ui: &mut egui::Ui, icon: &Option<egui::TextureHandle>) {
    ui.horizontal(|ui| {
        match icon {
            Some(t) => {
                ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(64.0, 64.0)).corner_radius(14));
            }
            None => {
                ui.allocate_exact_size(egui::vec2(64.0, 64.0), egui::Sense::hover());
            }
        }
        ui.vertical(|ui| {
            ui.add_space(2.0);
            ui.label(egui::RichText::new("Minecraft for Switch 2").size(26.0).strong());
            ui.label(egui::RichText::new("Sets up Minecraft: Java Edition on your SD card").color(MUTED));
        });
    });
    ui.add_space(8.0);
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
        if self.icon.is_none() {
            if let Some((rgba, w, h)) = icon_rgba() {
                let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                self.icon = Some(ctx.load_texture("icon", image, egui::TextureOptions::LINEAR));
            }
        }
        // The main button stays pinned to the bottom, whatever the window's size or scaling.
        let label = match self.screen {
            Screen::Start if self.skip_login => Some("Start"),
            Screen::Start => Some("Sign in with Microsoft and start"),
            Screen::Done => Some("Close"),
            Screen::Failed => Some("Back"),
            Screen::Running => None,
        };
        if let Some(label) = label {
            let mut clicked = false;
            egui::TopBottomPanel::bottom("main_button")
                .frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin { left: 28, right: 28, top: 8, bottom: 22 }))
                .show_separator_line(false)
                .show(ctx, |ui| clicked = primary_button(ui, label));
            if clicked {
                match self.screen {
                    Screen::Start => self.start(ctx),
                    Screen::Done => std::process::exit(0),
                    _ => self.screen = Screen::Start,
                }
            }
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin { left: 28, right: 28, top: 22, bottom: 0 }))
            .show(ctx, |ui| {
                header(ui, &self.icon);
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.screen {
                    Screen::Start => self.start_screen(ui),
                    Screen::Running => self.running_screen(ui),
                    Screen::Done => self.done_screen(ui),
                    Screen::Failed => self.failed_screen(ui),
                });
            });
    }
}

impl App {
    fn start_screen(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.label(egui::RichText::new("Before you start").strong().size(17.0));
            for line in [
                "Minecraft: Java Edition on your Microsoft account",
                "An internet connection and about 5 GB of free space",
                "Your Switch 2 SD card in this computer (or pick a folder)",
            ] {
                ui.label(egui::RichText::new(format!("•  {line}")).color(MUTED));
            }
            ui.label(egui::RichText::new("It takes about 5 minutes on a fast connection (a 1 GB download, then a few minutes of preparing).").color(MUTED));
        });
        card(ui, |ui| {
            ui.label(egui::RichText::new("Where should the game go?").strong().size(17.0));
            let name = |t: &Target| match t {
                Target::Card(p) => p.display().to_string(),
                Target::FolderOnly => "Only make the files on this computer".to_string(),
            };
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("target")
                    .width(ui.available_width() - 150.0)
                    .selected_text(name(&self.target))
                    .show_ui(ui, |ui| {
                        for card in self.cards.clone() {
                            let t = Target::Card(card);
                            let label = name(&t);
                            ui.selectable_value(&mut self.target, t, label);
                        }
                        ui.selectable_value(&mut self.target, Target::FolderOnly, "Only make the files on this computer");
                    });
                if small_button(ui, "Browse...") {
                    if let Some(dir) = rfd::FileDialog::new().set_title("Choose the SD card (or a folder)").pick_folder() {
                        self.target = Target::Card(dir);
                    }
                }
            });
            if self.cards.is_empty() && self.target == Target::FolderOnly {
                ui.label(
                    egui::RichText::new("No SD card found. Insert it and restart this program, or browse to a folder.")
                        .color(WARN)
                        .size(14.0),
                );
            }
            if !self.skip_login {
                ui.add_space(4.0);
                ui.checkbox(&mut self.save_login, "Keep my login on the card so I can play online without signing in again");
                ui.label(
                    egui::RichText::new("Anyone holding the card could use that login. Leave it off to sign in on the console instead.")
                        .color(MUTED)
                        .size(13.5),
                );
            }
        });
    }

    fn running_screen(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            for (i, name) in STEPS.iter().enumerate() {
                if i == 4 && matches!(self.target, Target::FolderOnly) {
                    continue;
                }
                let mark = if i < self.step {
                    Mark::Done
                } else if i == self.step {
                    Mark::Now
                } else {
                    Mark::Waiting
                };
                step_row(ui, mark, name);
            }
        });
        if let Some((uri, code)) = self.code.clone() {
            card(ui, |ui| {
                ui.label("A page opened in your browser. Enter this code there and sign in with the account that owns Minecraft:");
                egui::Frame::new()
                    .fill(BG)
                    .corner_radius(10)
                    .inner_margin(egui::Margin::symmetric(18, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.vertical_centered(|ui| {
                            ui.label(egui::RichText::new(&code).size(38.0).strong().monospace().color(ACCENT_HI));
                        });
                    });
                ui.horizontal(|ui| {
                    if small_button(ui, "Copy code") {
                        ui.ctx().copy_text(code.clone());
                    }
                    if small_button(ui, "Open the page again") {
                        open_url(&uri);
                    }
                });
                ui.label(egui::RichText::new(format!("Page did not open? Go to {uri}")).color(MUTED).size(13.5));
            });
        } else {
            card(ui, |ui| {
                if let Some(who) = &self.who {
                    ui.label(egui::RichText::new(format!("Signed in as {who}")).color(ACCENT_HI));
                }
                let known = self.step == 1 || (self.step == 2 && self.bar > 0.0);
                bar(ui, known.then_some(self.bar));
                ui.label(egui::RichText::new(&self.detail).color(MUTED).size(14.0));
            });
        }
        ui.label(
            egui::RichText::new("Keep this window open. If you close it, run it again and it continues.")
                .color(MUTED)
                .size(13.5),
        );
    }

    fn done_screen(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            step_row(ui, Mark::Done, "All done");
            if self.copied {
                ui.label(format!("Minecraft is on your SD card ({}).", self.folder.display()));
                ui.label("Next: eject the card safely, put it in your Switch 2, open the Homebrew Menu (hold R while starting any game) and choose Minecraft.");
            } else {
                ui.label("The files are ready. Copy everything inside this folder to the root of your SD card:");
                ui.label(egui::RichText::new(self.folder.display().to_string()).color(MUTED));
                if small_button(ui, "Open the folder") {
                    let _ = Command::new("explorer").arg(&self.folder).spawn();
                }
            }
        });
    }

    fn failed_screen(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.label(egui::RichText::new("Setup stopped").size(24.0).strong().color(ERR));
            egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                ui.label(&self.error);
            });
            ui.label(egui::RichText::new("Trying again continues where it stopped.").color(MUTED));
        });
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut viewport = egui::ViewportBuilder::default()
            .with_inner_size([680.0, 720.0])
            .with_min_inner_size([560.0, 560.0]);
    if let Some((rgba, width, height)) = icon_rgba() {
        viewport = viewport.with_icon(egui::IconData { rgba, width, height });
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native(
        "Minecraft for Switch 2",
        options,
        Box::new(move |cc| {
            style(&cc.egui_ctx);
            cc.egui_ctx.set_pixels_per_point(1.15);
            let mut app = App::new(&args);
            if app.auto {
                app.start(&cc.egui_ctx);
            }
            Ok(Box::new(app))
        }),
    )
}
