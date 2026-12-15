use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::canvas::{Align, Canvas, HEIGHT, fit, fit_end, width};
use crate::config::{self, Config};
use crate::keys::{self, Keyboard};
use crate::library::Song;
use crate::picker::{Kind, Picker};
use crate::station::Station;
use crate::stations;
use crate::timetable::{RATE, now};
use crate::{folder, larp, logo, vicehook};

#[derive(Default)]
pub struct Menu {
    open: bool,
    closed_at: Option<Instant>,
    in_details: bool,
    item: usize,
    row: usize,
    first_item: usize,
    first_row: usize,
    confirming: bool,
    page: Page,
    notice: Option<(String, Instant)>,
    view: View,
    images: HashMap<PathBuf, Option<i32>>,
    last_folder: Option<PathBuf>,
}

#[derive(Default)]
enum Page {
    #[default]
    Details,
    Name {
        of: Option<String>,
        text: String,
    },
    Key(&'static str),
    Pick {
        target: Target,
        picker: Picker,
    },
}

enum Target {
    NewStation(String),
    Folder(String),
    AdvertFolder(String),
    Logo(String),
}

#[derive(Default)]
struct View {
    built: Option<Instant>,
    items: Vec<Item>,
    rows: Vec<Row>,
}

struct Item {
    kind: ItemKind,
    title: String,
    detail: String,
    logo: Option<u64>,
    songs: String,
}

#[derive(Clone)]
enum ItemKind {
    Mine(String, Option<Arc<Station>>),
    Friend(Arc<Station>),
    Add,
    Settings,
}

struct Row {
    action: Action,
    label: String,
    value: String,
}

#[derive(Clone, PartialEq)]
enum Action {
    TuneIn,
    Skip,
    Rename,
    Logo,
    RemoveFolder(PathBuf),
    AddFolder,
    Adverts,
    AdvertEvery,
    AdvertsPerBreak,
    AddAdvertFolder,
    RemoveAdvertFolder(PathBuf),
    RemoveStation,
    AddStation,
    Volume,
    Normalize,
    TargetLufs,
    MaxGain,
    Share,
    Key(&'static str),
}

const REFRESH: Duration = Duration::from_millis(250);
const NOTICE: Duration = Duration::from_secs(4);
const RELEASE: Duration = Duration::from_secs(1);
const VOLUME_STEP: f32 = 1.0;

const WIDTH: f32 = 1480.0;
const SIDE: f32 = 40.0;
const TOP: f32 = 97.0;
const HEAD: f32 = 76.0;
const RULE: f32 = 4.0;
const FOOT: f32 = 52.0;
const LIST: f32 = 0.4;
const PAD: f32 = 26.0;
const ITEM: f32 = 66.0;
const ITEM_LOGO: f32 = 50.0;
const ROW: f32 = 48.0;
const LOGO: f32 = 190.0;
const TITLE: f32 = 100.0;
const BIG: f32 = 32.0;
const NORMAL: f32 = 22.0;
const SMALL: f32 = 18.0;

const PANEL: u32 = 0x0E09_22ED;
const FOOTER: u32 = 0x0604_12F2;
const TEXT: u32 = 0xFFF4_E0FF;
const DIM: u32 = 0xA79F_C4FF;
const ACCENT: u32 = 0x2FE6_D0FF;
const SELECTED: u32 = 0x2FE6_D028;
const HELD: u32 = 0xFFF4_E014;
const LINE: u32 = 0xFFF4_E018;
const EMPTY: u32 = 0xFFF4_E017;
const KEYCAP: u32 = 0xFFF4_E021;
const RULE_COLORS: [u32; 3] = [0xFFD2_3FFF, 0xFF5D_73FF, 0x4A1A_6BFF];

impl Menu {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn update(&mut self, keyboard: &Keyboard) {
        let config = stations::config();
        let toggled = keyboard.pressed().contains(&config.menu) && vicehook::can_draw();
        if !self.open && !toggled {
            self.release(keyboard);
            return;
        }
        if !self.open {
            self.open = true;
            self.page = Page::Details;
            self.view.built = None;
        } else if toggled && matches!(self.page, Page::Details) {
            self.close();
        } else {
            self.press_all(keyboard, &config);
        }
        vicehook::keep_input_from_game();
        if !self.open {
            return;
        }
        if self.view.built.is_none_or(|at| at.elapsed() >= REFRESH) {
            self.rebuild();
        }
        self.draw(&Canvas::of_window());
    }

    fn release(&mut self, keyboard: &Keyboard) {
        if self.closed_at.is_some_and(|at| keyboard.any_down() && at.elapsed() < RELEASE) {
            vicehook::keep_input_from_game();
            return;
        }
        self.closed_at = None;
    }

    fn close(&mut self) {
        self.open = false;
        self.closed_at = Some(Instant::now());
    }

    fn press_all(&mut self, keyboard: &Keyboard, config: &Config) {
        if let Page::Name { text, .. } = &mut self.page {
            let typed = keyboard.typed();
            let letters = typed.chars().filter(|letter| !letter.is_control() && !"[]".contains(*letter));
            let room = config::NAME_MAX.saturating_sub(text.chars().count());
            text.extend(letters.take(room));
        }
        for key in keyboard.pressed() {
            self.press(*key, config);
            self.rebuild();
        }
    }

    fn press(&mut self, key: u32, config: &Config) {
        match std::mem::take(&mut self.page) {
            Page::Details => self.press_in_details(key, config),
            Page::Name { of, text } => self.press_in_name(key, of, text, config),
            Page::Key(setting) => self.press_for_key(key, setting, config),
            Page::Pick { target, picker } => self.press_in_picker(key, target, picker),
        }
    }

    fn press_in_details(&mut self, key: u32, config: &Config) {
        let action = self.view.rows.get(self.row).map(|row| row.action.clone()).filter(|_| self.in_details);
        let confirming = std::mem::take(&mut self.confirming);
        match key {
            keys::UP => self.step(-1),
            keys::DOWN => self.step(1),
            keys::LEFT if action == Some(Action::Volume) => change_volume(config, -VOLUME_STEP),
            keys::RIGHT if action == Some(Action::Volume) => change_volume(config, VOLUME_STEP),
            keys::LEFT if action == Some(Action::TargetLufs) => change_target(config, -1.0),
            keys::RIGHT if action == Some(Action::TargetLufs) => change_target(config, 1.0),
            keys::LEFT if action == Some(Action::MaxGain) => change_max_gain(config, -1.0),
            keys::RIGHT if action == Some(Action::MaxGain) => change_max_gain(config, 1.0),
            keys::LEFT if matches!(action, Some(Action::AdvertEvery | Action::AdvertsPerBreak)) => {
                if let Some(action) = action { self.change_adverts(action, -1); }
            }
            keys::RIGHT if matches!(action, Some(Action::AdvertEvery | Action::AdvertsPerBreak)) => {
                if let Some(action) = action { self.change_adverts(action, 1); }
            }
            keys::RIGHT => self.in_details = !self.view.rows.is_empty(),
            keys::LEFT => self.in_details = false,
            keys::ESCAPE if self.in_details => self.in_details = false,
            keys::ESCAPE => self.close(),
            keys::ENTER => match action {
                Some(action) => self.act(action, confirming, config),
                None if matches!(self.kind(), Some(ItemKind::Add)) => self.act(Action::AddStation, false, config),
                None => self.in_details = !self.view.rows.is_empty(),
            },
            _ => {}
        }
    }

    fn change_adverts(&mut self, action: Action, by: isize) {
        let Some(ItemKind::Mine(name, _)) = self.kind().cloned() else { return; };
        let config = stations::config();
        let Some(entry) = config.stations.iter().find(|entry| entry.name == name) else { return; };
        let (key, current, max) = match action {
            Action::AdvertEvery => ("advert_every_songs", entry.advert_every_songs, 20),
            Action::AdvertsPerBreak => ("adverts_per_break", entry.adverts_per_break, 4),
            _ => return,
        };
        let next = current.saturating_add_signed(by).clamp(1, max);
        if next != current {
            stations::edit(|file| file.set_station_advert(&name, key, &next.to_string()));
        }
    }
    fn press_in_name(&mut self, key: u32, of: Option<String>, mut text: String, config: &Config) {
        match key {
            keys::ESCAPE => return,
            keys::BACKSPACE => {
                text.pop();
            }
            keys::ENTER => {
                let name = config::clean_name(&text);
                let taken = config.stations.iter().any(|station| config::same(&station.name, &name) && of.as_ref() != Some(&station.name));
                if !name.is_empty() && !taken {
                    self.name(of, name);
                    return;
                }
                self.tell(if taken { "You already have a station with this name" } else { "Type a name first" });
            }
            _ => {}
        }
        self.page = Page::Name { of, text };
    }

    fn name(&mut self, of: Option<String>, name: String) {
        match of {
            Some(old) if old == name => {}
            Some(old) => stations::rename(&old, &name),
            None => self.pick(Kind::Folder, Target::NewStation(name)),
        }
    }

    fn press_for_key(&mut self, key: u32, setting: &'static str, config: &Config) {
        if key == keys::ESCAPE {
            return;
        }
        let taken = [("next", config.next), ("back", config.back), ("menu", config.menu)].iter().any(|(other, code)| *other != setting && *code == key);
        let Some(name) = keys::name(key).filter(|_| !taken) else {
            self.tell(if taken { "This key is already used here" } else { "Use F1 to F12, Home, End, Insert, Delete, Pause or Page Up/Down" });
            self.page = Page::Key(setting);
            return;
        };
        stations::set(setting, name);
    }

    fn press_in_picker(&mut self, key: u32, target: Target, mut picker: Picker) {
        let mut picked = None;
        match key {
            keys::UP => picker.step(-1),
            keys::DOWN => picker.step(1),
            keys::ENTER | keys::RIGHT => picked = picker.enter(key == keys::ENTER),
            keys::LEFT | keys::ESCAPE if !picker.leave() => return,
            _ => {}
        }
        match picked {
            Some(picked) => self.use_picked(target, &picked),
            None => self.page = Page::Pick { target, picker },
        }
    }

    fn use_picked(&mut self, target: Target, picked: &Path) {
        self.last_folder = picked.parent().map(PathBuf::from).or(self.last_folder.take());
        match target {
            Target::NewStation(name) => {
                stations::add(&name, picked);
                self.item = stations::config().stations.len().saturating_sub(1);
                self.in_details = false;
                self.tell(&format!("{name} joins the radio once its songs are read"));
            }
            Target::Folder(station) => {
                if stations::config().stations.iter().any(|entry| entry.name == station && entry.folders.iter().any(|folder| folder == picked)) {
                    self.tell("This folder is already in the station");
                    return;
                }
                stations::add_folder(&station, picked);
            }
            Target::AdvertFolder(station) => {
                if picked.as_os_str().is_empty() { return; }
                let config = stations::config();
                if let Some(entry) = config.stations.iter().find(|entry| entry.name == station) {
                    if entry.advert_folders.iter().any(|folder| folder == picked) {
                        self.tell("This advert folder is already in the station");
                        return;
                    }
                    if entry.folders.iter().any(|folder| folder.starts_with(picked)) {
                        self.tell("Choose an advert folder separate from your music");
                        return;
                    }
                    stations::edit(|file| file.add_advert_folder(&station, picked));
                }
            }
            Target::Logo(station) => stations::edit(|file| file.set_logo(&station, Some(picked).filter(|path| !path.as_os_str().is_empty()))),
        }
    }

    fn act(&mut self, action: Action, confirmed: bool, config: &Config) {
        let (name, station) = match self.kind().cloned() {
            Some(ItemKind::Mine(name, station)) => (name, station),
            Some(ItemKind::Friend(station)) => (station.name(), Some(station)),
            _ => (String::new(), None),
        };
        match action {
            Action::TuneIn => {
                let tuned = station.is_some_and(|station| larp::tune_in(station.hash));
                self.tell(&if tuned { format!("Tuned in to {name}") } else { "Get in a car to tune in".into() });
            }
            Action::Skip => {
                if let Some(station) = station {
                    stations::skip(&station, 1);
                }
            }
            Action::Rename => self.page = Page::Name { text: name.clone(), of: Some(name) },
            Action::Logo => self.pick(Kind::Image, Target::Logo(name)),
            Action::AddFolder => self.pick(Kind::Folder, Target::Folder(name)),
            Action::Adverts => {
                let config = stations::config();
                if let Some(entry) = config.stations.iter().find(|entry| entry.name == name) {
                    stations::edit(|file| file.set_station_advert(&name, "adverts", if entry.adverts { "no" } else { "yes" }));
                }
            }
            Action::AdvertEvery | Action::AdvertsPerBreak => self.change_adverts(action, 1),
            Action::AddAdvertFolder => self.pick(Kind::Folder, Target::AdvertFolder(name)),
            Action::RemoveFolder(_) | Action::RemoveAdvertFolder(_) | Action::RemoveStation if !confirmed => self.confirming = true,
            Action::RemoveAdvertFolder(folder) => stations::edit(|file| file.remove_advert_folder(&name, &folder)),
            Action::RemoveFolder(folder) => stations::edit(|file| file.remove_folder(&name, &folder)),
            Action::RemoveStation => {
                stations::edit(|file| file.remove_station(&name));
                self.in_details = false;
                self.tell(&format!("{name} is removed, its music files are untouched"));
            }
            Action::AddStation if config.stations.len() >= stations::MAX => self.tell(&format!("The radio holds {} stations at most", stations::MAX)),
            Action::AddStation => self.page = Page::Name { of: None, text: String::new() },
            Action::Volume | Action::TargetLufs | Action::MaxGain => {}
            Action::Normalize => stations::set("normalize_loudness", if config.normalize_loudness { "no" } else { "yes" }),
            Action::Share => stations::set("share", if config.share { "no" } else { "yes" }),
            Action::Key(setting) => self.page = Page::Key(setting),
        }
    }

    fn pick(&mut self, kind: Kind, target: Target) {
        let start = self.last_folder.clone().unwrap_or_else(stations::windows_music);
        self.page = Page::Pick { target, picker: Picker::new(kind, Some(start)) };
    }

    fn step(&mut self, by: isize) {
        let (at, count) = if self.in_details { (&mut self.row, self.view.rows.len()) } else { (&mut self.item, self.view.items.len()) };
        *at = at.saturating_add_signed(by).min(count.saturating_sub(1));
        if !self.in_details {
            (self.row, self.first_row) = (0, 0);
        }
    }

    fn kind(&self) -> Option<&ItemKind> {
        self.view.items.get(self.item).map(|item| &item.kind)
    }

    fn tell(&mut self, text: &str) {
        self.notice = Some((text.to_string(), Instant::now()));
    }

    fn rebuild(&mut self) {
        let config = stations::config();
        let items = items(&config);
        let chosen = self.view.items.get(self.item).map(|item| (std::mem::discriminant(&item.kind), item.title.clone()));
        let kept = chosen.and_then(|chosen| items.iter().position(|item| (std::mem::discriminant(&item.kind), item.title.clone()) == chosen));
        self.item = kept.unwrap_or(self.item).min(items.len().saturating_sub(1));
        let rows = items.get(self.item).map(|item| rows(&item.kind, &config)).unwrap_or_default();
        self.row = self.row.min(rows.len().saturating_sub(1));
        self.view = View { built: Some(Instant::now()), items, rows };
    }

    fn draw(&mut self, canvas: &Canvas) {
        let panel = WIDTH.min(canvas.width - 2.0 * SIDE);
        let left = ((canvas.width - panel) / 2.0).round();
        let bottom = HEIGHT - TOP;
        let body = TOP + HEAD + RULE;
        let split = (left + panel * LIST).round();
        let height = bottom - FOOT - body;
        canvas.rect([left, TOP, panel, bottom - FOOT - TOP], PANEL);
        canvas.text("ViceRadio", [left + PAD, TOP + HEAD / 2.0], BIG, TEXT, Align::Left);
        canvas.rule([left, TOP + HEAD, panel, RULE], RULE_COLORS);
        canvas.rect([split, body, 1.0, height], LINE);
        self.draw_list(canvas, [left, body, split - left, height]);
        self.draw_page(canvas, [split + PAD, body + PAD, left + panel - split - 2.0 * PAD, height - 2.0 * PAD]);
        self.draw_footer(canvas, [left, bottom - FOOT, panel, FOOT]);
    }

    fn draw_list(&mut self, canvas: &Canvas, [x, y, w, h]: [f32; 4]) {
        let shown = (h / ITEM) as usize;
        self.first_item = scroll(self.first_item, self.item, shown, self.view.items.len());
        let active = !self.in_details && matches!(self.page, Page::Details);
        let text = x + PAD + ITEM_LOGO + 18.0;
        let room = x + w - text - 12.0;
        for (line, item) in self.view.items.iter().skip(self.first_item).take(shown).enumerate() {
            let top = y + line as f32 * ITEM;
            let middle = top + ITEM / 2.0;
            if self.first_item + line == self.item {
                draw_selection(canvas, [x, top, w, ITEM], active);
            }
            let sign = if matches!(item.kind, ItemKind::Add) { "+" } else { "" };
            draw_logo(canvas, &mut self.images, item.logo, [x + PAD, middle - ITEM_LOGO / 2.0, ITEM_LOGO, ITEM_LOGO], sign);
            let title = if item.detail.is_empty() { middle } else { middle - 13.0 };
            canvas.text(&fit(&item.title, room, NORMAL), [text, title], NORMAL, TEXT, Align::Left);
            canvas.text(&fit(&item.detail, room, SMALL), [text, middle + 14.0], SMALL, DIM, Align::Left);
        }
        draw_scroll(canvas, [x + w - 5.0, y, 4.0, h], self.first_item, shown, self.view.items.len());
    }

    fn draw_page(&mut self, canvas: &Canvas, area: [f32; 4]) {
        match &self.page {
            Page::Details | Page::Key(_) => self.draw_details(canvas, area),
            Page::Name { of, text } => draw_name(canvas, area, if of.is_some() { "New name" } else { "Name of the station" }, text),
            Page::Pick { target, picker } => draw_picker(canvas, &mut self.images, area, target, picker),
        }
    }

    fn draw_details(&mut self, canvas: &Canvas, [x, y, w, h]: [f32; 4]) {
        let Some(item) = self.view.items.get(self.item) else {
            return;
        };
        let mut top = y + TITLE;
        if matches!(item.kind, ItemKind::Mine(..) | ItemKind::Friend(_)) {
            draw_logo(canvas, &mut self.images, item.logo, [x, y, LOGO, LOGO], "");
            let (text, room, middle) = (x + LOGO + PAD, w - LOGO - PAD, y + LOGO / 2.0);
            canvas.text(&fit(&item.title, room, BIG), [text, middle - 40.0], BIG, TEXT, Align::Left);
            canvas.text(&fit(&item.detail, room, NORMAL), [text, middle + 4.0], NORMAL, DIM, Align::Left);
            canvas.text(&fit(&item.songs, room, NORMAL), [text, middle + 40.0], NORMAL, ACCENT, Align::Left);
            top = y + LOGO + PAD;
        } else {
            draw_title(canvas, [x, y], &item.title, &fit(&item.songs, w, NORMAL));
        }
        let shown = ((y + h - top) / ROW) as usize;
        self.first_row = scroll(self.first_row, self.row, shown, self.view.rows.len());
        for (line, row) in self.view.rows.iter().skip(self.first_row).take(shown).enumerate() {
            let chosen = self.in_details && self.first_row + line == self.row;
            let value = match &self.page {
                Page::Key(setting) if row.action == Action::Key(setting) => "Press a key",
                _ if chosen && self.confirming => "Press Enter again to remove",
                _ => &row.value,
            };
            draw_row(canvas, [x, top + line as f32 * ROW, w], &row.label, value, chosen);
        }
        draw_scroll(canvas, [x + w + 8.0, top, 4.0, shown as f32 * ROW], self.first_row, shown, self.view.rows.len());
    }

    fn draw_footer(&mut self, canvas: &Canvas, [x, y, w, h]: [f32; 4]) {
        canvas.rect([x, y, w, h], FOOTER);
        let middle = y + h / 2.0;
        let on_volume = self.view.rows.get(self.row).is_some_and(|row| matches!(row.action, Action::Volume | Action::TargetLufs | Action::MaxGain | Action::AdvertEvery | Action::AdvertsPerBreak));
        let hints: &[(&str, &str)] = match &self.page {
            Page::Details if !self.in_details => &[("Up Down", "Choose"), ("Enter", "Open"), ("Esc", "Close")],
            Page::Details if on_volume => &[("Left Right", "Change"), ("Esc", "Back to the list")],
            Page::Details => &[("Up Down", "Choose"), ("Enter", "Change"), ("Left", "Back to the list")],
            Page::Name { .. } => &[("Enter", "Save"), ("Esc", "Cancel")],
            Page::Key(_) => &[("Esc", "Cancel")],
            Page::Pick { .. } => &[("Enter", "Open or use"), ("Left", "Back")],
        };
        let mut at = x + PAD;
        for (key, does) in hints {
            let cap = width(key, SMALL) + 18.0;
            canvas.rect([at, middle - 14.0, cap, 28.0], KEYCAP);
            canvas.text(key, [at + cap / 2.0, middle], SMALL, TEXT, Align::Middle);
            canvas.text(does, [at + cap + 9.0, middle], SMALL, DIM, Align::Left);
            at += cap + width(does, SMALL) + 37.0;
        }
        self.notice = self.notice.take().filter(|(_, at)| at.elapsed() < NOTICE);
        if let Some((text, _)) = &self.notice {
            canvas.text(&fit(text, x + w - PAD - at, SMALL), [x + w - PAD, middle], SMALL, ACCENT, Align::Right);
        }
    }
}

pub fn song_name(song: &Song) -> String {
    if song.artist.is_empty() {
        return song.title.clone();
    }
    format!("{} - {}", song.artist, song.title)
}

fn items(config: &Config) -> Vec<Item> {
    let mine = stations::mine();
    let own = config.stations.iter().take(stations::MAX).map(|entry| {
        let station = mine.iter().find(|station| station.name() == entry.name).cloned();
        let (detail, logo, songs) = match &station {
            Some(station) => describe(station),
            None => ("Reading the songs".to_string(), None, String::new()),
        };
        Item { kind: ItemKind::Mine(entry.name.clone(), station), title: entry.name.clone(), detail, logo, songs }
    });
    let friends = stations::friends().into_iter().map(|station| {
        let (detail, logo, songs) = describe(&station);
        Item { title: station.name(), kind: ItemKind::Friend(station), detail, logo, songs }
    });
    let plain = |kind, title: &str, about: &str| Item { kind, title: title.into(), detail: String::new(), logo: None, songs: about.into() };
    let add = plain(ItemKind::Add, "Add a station", "Give it a name, then pick a folder of MP3, M4A or FLAC files");
    own.chain(friends).chain([add, plain(ItemKind::Settings, "Settings", "For every station")]).collect()
}

fn rows(kind: &ItemKind, config: &Config) -> Vec<Row> {
    let row = |action, label: &str, value: &str| Row { action, label: label.to_string(), value: value.to_string() };
    let key = |setting, label, code| row(Action::Key(setting), label, keys::name(code).unwrap_or_default());
    match kind {
        ItemKind::Mine(name, station) => {
            let Some(entry) = config.stations.iter().find(|entry| entry.name == *name) else {
                return Vec::new();
            };
            let songs = station.as_ref().map(|station| station.state().songs.clone()).unwrap_or_default();
            let logo = entry.logo.as_ref().and_then(|logo| logo.file_name()).map_or("ViceRadio logo".into(), |name| name.to_string_lossy());
            let mut rows = Vec::new();
            if !songs.is_empty() {
                rows.extend([row(Action::TuneIn, "Tune in", ""), row(Action::Skip, "Skip this song", "")]);
            }
            rows.extend([row(Action::Rename, "Name", name), row(Action::Logo, "Logo", &logo)]);
            rows.extend(entry.folders.iter().map(|folder| {
                let count = songs.iter().filter(|song| song.path.starts_with(folder)).count();
                row(Action::RemoveFolder(folder.clone()), &folder.display().to_string(), &count_songs(count))
            }));
            rows.push(row(Action::AddFolder, "Add a folder", ""));
            rows.push(row(Action::Adverts, "Commercial breaks", if !entry.adverts { "Off" } else if entry.advert_folders.is_empty() { "On - choose a folder" } else { "On" }));
            rows.push(row(Action::AdvertEvery, "Break every", &format!("{} songs", entry.advert_every_songs)));
            rows.push(row(Action::AdvertsPerBreak, "Adverts per break", &entry.adverts_per_break.to_string()));
            rows.extend(entry.advert_folders.iter().map(|folder| {
                row(Action::RemoveAdvertFolder(folder.clone()), "Advert folder", &folder.display().to_string())
            }));
            rows.push(row(Action::AddAdvertFolder, "Add an advert folder", "Browse"));
            if config.stations.len() > 1 {
                rows.push(row(Action::RemoveStation, "Remove this station", ""));
            }
            rows
        }
        ItemKind::Friend(_) => vec![row(Action::TuneIn, "Tune in", "")],
        ItemKind::Add => Vec::new(),
        ItemKind::Settings => vec![
            row(Action::Volume, "Volume", &format!("{:+} dB", config.volume)),
            row(Action::Normalize, "Normalize song loudness", if config.normalize_loudness { "Yes" } else { "No" }),
            row(Action::TargetLufs, "Target loudness", &format!("{} LUFS", config.target_lufs)),
            row(Action::MaxGain, "Maximum song boost", &format!("+{} dB", config.max_gain_db)),
            row(Action::Share, "Share my stations in co-op", if config.share { "Yes" } else { "No" }),
            key("next", "Next song", config.next),
            key("back", "Previous song", config.back),
            key("menu", "This menu", config.menu),
        ],
    }
}

fn describe(station: &Station) -> (String, Option<u64>, String) {
    let mut state = station.state();
    let song = state.playing(now()).and_then(|slot| state.songs.get(slot.song).map(song_name));
    let detail = song.unwrap_or_else(|| if stations::busy() { "Reading the songs".into() } else { "No MP3, M4A or FLAC files found".into() });
    (detail, state.logo, format!("{}, {}", count_songs(state.songs.len()), hours(state.length())))
}

fn change_target(config: &Config, by: f32) {
    stations::set("target_lufs", &(config.target_lufs + by).clamp(-24.0, -8.0).to_string());
}
fn change_max_gain(config: &Config, by: f32) {
    stations::set("max_gain_db", &(config.max_gain_db + by).clamp(0.0, 12.0).to_string());
}
fn change_volume(config: &Config, by: f32) {
    stations::set("volume", &(config.volume + by).clamp(config::VOLUME_MIN, config::VOLUME_MAX).to_string());
}

fn draw_picker(canvas: &Canvas, images: &mut HashMap<PathBuf, Option<i32>>, [x, y, w, h]: [f32; 4], target: &Target, picker: &Picker) {
    let (title, below) = match target {
        Target::NewStation(name) | Target::Folder(name) => (format!("Folder for {name}"), 0.0),
        Target::AdvertFolder(name) => (format!("Advert folder for {name}"), 0.0),
        Target::Logo(name) => (format!("Logo for {name}"), LOGO + PAD),
    };
    let place = picker.folder().map_or_else(|| "This PC".to_string(), |folder| folder.display().to_string());
    draw_title(canvas, [x, y], &fit(&title, w, BIG), &fit_end(&place, w, NORMAL));
    let top = y + TITLE;
    let shown = ((h - TITLE - below) / ROW) as usize;
    let first = picker.row().saturating_sub(shown / 2).min(picker.len().saturating_sub(shown));
    for (line, at) in (first..picker.len()).take(shown).enumerate() {
        let (label, value) = picker.line(at);
        draw_row(canvas, [x, top + line as f32 * ROW, w], &label, &value, at == picker.row());
    }
    draw_scroll(canvas, [x + w + 8.0, top, 4.0, shown as f32 * ROW], first, shown, picker.len());
    if let Some(image) = picker.image().and_then(|path| image_of(images, path)) {
        canvas.image(image, [x, y + h - LOGO, LOGO, LOGO]);
    }
}

fn draw_name(canvas: &Canvas, [x, y, w, _]: [f32; 4], title: &str, text: &str) {
    canvas.text(title, [x, y + 20.0], BIG, TEXT, Align::Left);
    canvas.rect([x, y + 62.0, w, 60.0], SELECTED);
    canvas.rect([x, y + 120.0, w, 2.0], ACCENT);
    canvas.text(&format!("{}_", fit_end(text, w - 60.0, BIG)), [x + 16.0, y + 92.0], BIG, TEXT, Align::Left);
}

fn draw_title(canvas: &Canvas, [x, y]: [f32; 2], title: &str, about: &str) {
    canvas.text(title, [x, y + 20.0], BIG, TEXT, Align::Left);
    canvas.text(about, [x, y + 62.0], NORMAL, DIM, Align::Left);
}

fn draw_row(canvas: &Canvas, [x, y, w]: [f32; 3], label: &str, value: &str, chosen: bool) {
    let middle = y + ROW / 2.0;
    if chosen {
        draw_selection(canvas, [x, y, w, ROW], true);
    }
    canvas.rect([x, y + ROW - 1.0, w, 1.0], LINE);
    let value = fit(value, w * 0.5, NORMAL);
    let room = w - 48.0 - width(&value, NORMAL);
    canvas.text(&fit_end(label, room, NORMAL), [x + 18.0, middle], NORMAL, TEXT, Align::Left);
    canvas.text(&value, [x + w - 18.0, middle], NORMAL, DIM, Align::Right);
}

fn draw_logo(canvas: &Canvas, images: &mut HashMap<PathBuf, Option<i32>>, logo: Option<u64>, area: [f32; 4], sign: &str) {
    if let Some(image) = logo.and_then(|key| image_of(images, &logo::image_file(&folder::logos(), key))) {
        canvas.image(image, area);
        return;
    }
    let [x, y, w, h] = area;
    canvas.rect(area, EMPTY);
    canvas.text(sign, [x + w / 2.0, y + h / 2.0], BIG, TEXT, Align::Middle);
}

fn draw_selection(canvas: &Canvas, [x, y, w, h]: [f32; 4], active: bool) {
    canvas.rect([x, y, w, h], if active { SELECTED } else { HELD });
    if active {
        canvas.rect([x, y, 6.0, h], ACCENT);
    }
}

fn draw_scroll(canvas: &Canvas, [x, y, w, h]: [f32; 4], first: usize, shown: usize, count: usize) {
    if count <= shown {
        return;
    }
    let part = h / count as f32;
    canvas.rect([x, y + first as f32 * part, w, shown as f32 * part], DIM);
}

fn image_of(images: &mut HashMap<PathBuf, Option<i32>>, path: &Path) -> Option<i32> {
    if let Some(known) = images.get(path) {
        return *known;
    }
    let image = vicehook::load_image(path.to_str()?);
    images.insert(path.to_path_buf(), image);
    image
}

fn scroll(first: usize, chosen: usize, shown: usize, count: usize) -> usize {
    let lowest = (chosen + 1).saturating_sub(shown);
    first.clamp(lowest, chosen.max(lowest)).min(count.saturating_sub(shown))
}

fn count_songs(count: usize) -> String {
    if count == 1 { "1 song".into() } else { format!("{count} songs") }
}

fn hours(length: u64) -> String {
    let minutes = length / RATE / 60;
    if minutes < 60 { format!("{minutes} min") } else { format!("{} h {} min", minutes / 60, minutes % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chosen_line_stays_in_sight() {
        assert_eq!(scroll(0, 3, 5, 10), 0);
        assert_eq!(scroll(0, 7, 5, 10), 3);
        assert_eq!(scroll(6, 2, 5, 10), 2);
        assert_eq!(scroll(9, 9, 5, 6), 1);
        assert_eq!(scroll(4, 0, 5, 3), 0);
    }

    #[test]
    fn lengths_read_like_hours() {
        assert_eq!(hours(250 * 60 * RATE), "4 h 10 min");
        assert_eq!(hours(59 * 60 * RATE), "59 min");
    }
}
