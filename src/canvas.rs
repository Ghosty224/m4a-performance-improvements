use std::ffi::c_void;

use crate::vicehook;

pub struct Canvas {
    pub width: f32,
    unit: f32,
    window: [f32; 2],
}

#[derive(Clone, Copy)]
pub enum Align {
    Left,
    Middle,
    Right,
}

pub const HEIGHT: f32 = 1080.0;
const USUAL_WINDOW: [f32; 2] = [1920.0, 1080.0];
const SMALLEST: [i32; 2] = [320, 200];
const LETTER_MIDDLE: f32 = 0.74;
const CUT: &str = "...";

impl Canvas {
    pub fn of_window() -> Canvas {
        let window = window().unwrap_or(USUAL_WINDOW);
        let unit = window[1] / HEIGHT;
        Canvas { width: window[0] / unit, unit, window }
    }

    pub fn rect(&self, [x, y, w, h]: [f32; 4], color: u32) {
        let [left, top, right, bottom] = [x, y, x + w, y + h].map(|value| (value * self.unit).round());
        let [width, height] = self.window;
        vicehook::draw_rect(left / width, top / height, (right - left).max(1.0) / width, (bottom - top).max(1.0) / height, color);
    }

    pub fn image(&self, image: i32, area: [f32; 4]) {
        let [x, y, w, h] = area.map(|value| (value * self.unit).round());
        let [width, height] = self.window;
        vicehook::draw_image(image, x / width, y / height, w / width, h / height);
    }

    pub fn text(&self, text: &str, [x, middle]: [f32; 2], size: f32, color: u32, align: Align) {
        let [width, height] = self.window;
        let top = ((middle - size * LETTER_MIDDLE) * self.unit).round();
        vicehook::draw_text(text, (x * self.unit).round() / width, top / height, size * self.unit / height, color, align as i32);
    }

    pub fn rule(&self, [x, y, w, h]: [f32; 4], [first, middle, last]: [u32; 3]) {
        const STEPS: usize = 48;
        const MIDDLE: f32 = 0.6;
        for step in 0..STEPS {
            let at = step as f32 / STEPS as f32;
            let color = if at < MIDDLE { mix(first, middle, at / MIDDLE) } else { mix(middle, last, (at - MIDDLE) / (1.0 - MIDDLE)) };
            self.rect([x + w * at, y, w / STEPS as f32, h], color);
        }
    }
}

pub fn fit(text: &str, room: f32, size: f32) -> String {
    if width(text, size) <= room {
        return text.to_string();
    }
    let room = room - width(CUT, size);
    let mut used = 0.0;
    let fits = |letter: &char| {
        used += letter_width(*letter) * size;
        used <= room
    };
    let kept: String = text.chars().take_while(fits).collect();
    format!("{}{CUT}", kept.trim_end())
}

pub fn fit_end(text: &str, room: f32, size: f32) -> String {
    let reversed: String = text.chars().rev().collect();
    fit(&reversed, room, size).chars().rev().collect()
}

pub fn width(text: &str, size: f32) -> f32 {
    text.chars().map(letter_width).sum::<f32>() * size
}

fn letter_width(letter: char) -> f32 {
    match letter {
        'i' | 'j' | 'l' | 'I' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' => 0.27,
        ' ' | 'f' | 'r' | 't' | '(' | ')' | '[' | ']' | '-' | '/' | '\\' => 0.37,
        'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.91,
        'A'..='Z' | '&' => 0.69,
        '\u{2e80}'.. => 1.02,
        _ => 0.57,
    }
}

fn mix(a: u32, b: u32, at: f32) -> u32 {
    let parts = a.to_be_bytes().into_iter().zip(b.to_be_bytes()).map(|(a, b)| (f32::from(a) + (f32::from(b) - f32::from(a)) * at).round() as u32);
    parts.fold(0, |color, part| color << 8 | part)
}

fn window() -> Option<[f32; 2]> {
    let mut area = [0i32; 4];
    let found = unsafe { GetClientRect(GetForegroundWindow(), &mut area) } != 0;
    (found && area[2] >= SMALLEST[0] && area[3] >= SMALLEST[1]).then_some([area[2] as f32, area[3] as f32])
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetForegroundWindow() -> *mut c_void;
    fn GetClientRect(window: *mut c_void, area: *mut [i32; 4]) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_is_cut_to_its_room() {
        assert_eq!(fit("Night Drive", 500.0, 20.0), "Night Drive");
        let cut = fit("A very long name for a station", 100.0, 20.0);
        assert!(cut.ends_with(CUT) && width(&cut, 20.0) <= 100.0);
        assert!(fit_end("F:\\Music\\Some\\Folder", 100.0, 20.0).ends_with("older"));
    }
}
