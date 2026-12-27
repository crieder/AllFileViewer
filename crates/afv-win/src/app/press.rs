//! Gedrückte Knöpfe: Solange die Maustaste gehalten wird, sieht der Knopf sichtbar
//! anders aus; ausgelöst wird beim Loslassen auf demselben Knopf, daneben passiert nichts. Danach
//! geht die Farbe in 90 ms zurück (sofort, wenn die Animationen in Windows abgeschaltet sind).

use super::*;

const FADE: Duration = Duration::from_millis(90);

/// Gehaltener oder gerade losgelassener Knopf, erkannt an seiner Fläche `[x, y, b, h]`.
#[derive(Clone, Copy, Default)]
pub(super) struct Press {
    rect: Option<[f32; 4]>,
    /// Maus noch auf dem Knopf.
    over: bool,
    /// Losgelassen: Beginn des Ausklingens.
    up: Option<Instant>,
}

impl Press {
    pub fn holding(&self) -> bool {
        self.rect.is_some() && self.up.is_none()
    }

    /// Wie stark der Knopf mit der Fläche `r` gedrückt erscheint (0 bis 1).
    pub fn amount(&self, r: &[f32; 4]) -> f32 {
        match self.up {
            _ if self.rect.as_ref() != Some(r) || !self.over => 0.0,
            Some(t) => (1.0 - t.elapsed().as_secs_f32() / FADE.as_secs_f32()).max(0.0),
            None => 1.0,
        }
    }

    /// Klingt noch aus (weiter zeichnen); danach zurücksetzen.
    pub fn fading(&mut self) -> bool {
        let Some(t) = self.up else { return false };
        if t.elapsed() >= FADE {
            *self = Press::default();
        }
        true
    }

    pub fn is_fading(&self) -> bool {
        self.up.is_some()
    }
}

/// Sind die Animationen in Windows eingeschaltet?
fn animations() -> bool {
    let mut on = windows::core::BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&mut on as *mut windows::core::BOOL).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    on.as_bool()
}

impl App {
    /// Fläche des Knopfs unter dem Punkt, in derselben Reihenfolge wie `tap`.
    fn button_at(&self, x: f32, y: f32) -> Option<[f32; 4]> {
        let at = |r: &[f32; 4]| inside(r, x, y);
        if self.over_info(x, y) {
            return self.info_hits.iter().map(|h| h.1).find(at);
        }
        if self.on_status(y) {
            return self.status.hits.iter().map(|h| h.1).find(at);
        }
        if let Some(h) = &self.help {
            return h.button_at(x, y);
        }
        let media = self.media_hits.get().filter(|_| self.cur_player().is_some());
        let grid = self.grid_hits.iter().filter(|_| self.grid_mode().is_some() && !self.on_strip(y)).map(|(_, r)| [r.x, r.y, r.w, r.h]);
        self.store_btn
            .into_iter()
            .chain(self.mail_hits.iter().map(|h| h.1))
            .chain(self.start_btns.iter().map(|h| h.1))
            .chain(self.strip_hits.iter().map(|h| h.1))
            .chain(grid)
            .chain(media.into_iter().flat_map(|m| [m.play, m.speed]))
            .find(at)
    }

    /// Maustaste gedrückt. true = auf einem Knopf, ausgelöst wird erst beim Loslassen.
    pub(super) fn press_down(&mut self, x: f32, y: f32) -> bool {
        let Some(r) = self.button_at(x, y) else { return false };
        self.press = Press { rect: Some(r), over: true, up: None };
        self.dirty = true;
        unsafe {
            SetCapture(self.hwnd);
        }
        true
    }

    pub(super) fn press_move(&mut self, x: f32, y: f32) {
        let over = self.press.rect.is_some_and(|r| inside(&r, x, y));
        self.dirty |= over != self.press.over;
        self.press.over = over;
    }

    /// Losgelassen: auslösen, wenn die Maus noch auf dem gedrückten Knopf steht.
    pub(super) fn press_up(&mut self, x: f32, y: f32) {
        let hit = self.press.rect.is_some() && self.button_at(x, y) == self.press.rect;
        if hit && animations() {
            self.press.up = Some(Instant::now());
        } else {
            self.press = Press::default();
        }
        self.dirty = true;
        unsafe {
            let _ = ReleaseCapture();
        }
        if hit {
            self.tap(x, y);
        }
    }

    /// Mausfang verloren (anderes Fenster im Vordergrund): Knopf loslassen, ohne auszulösen.
    pub(super) fn press_cancel(&mut self) {
        if self.press.holding() {
            self.press = Press::default();
            self.dirty = true;
        }
    }

    /// Vor einem Menü oder Dialog: den Knopf sofort losgelassen zeichnen, sonst bliebe er bis zum
    /// Schließen gedrückt stehen.
    pub(super) fn press_settle(&mut self) {
        if self.press.rect.is_some() {
            self.press = Press::default();
            self.render();
        }
    }

    /// Klick auf Knöpfe und Leisten. true = verbraucht (auch neben den Knöpfen einer Leiste).
    pub(super) fn tap(&mut self, x: f32, y: f32) -> bool {
        self.info_click(x, y) || self.status_click(x, y) || self.help_click(x, y) || self.click(x, y) || self.media_click(x, y)
    }
}

pub(super) fn inside(r: &[f32; 4], x: f32, y: f32) -> bool {
    x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amount_only_on_the_held_button() {
        let r = [10.0, 10.0, 20.0, 20.0];
        let mut p = Press { rect: Some(r), over: true, up: None };
        assert!(p.holding());
        assert_eq!(p.amount(&r), 1.0);
        assert_eq!(p.amount(&[0.0; 4]), 0.0);
        p.over = false;
        assert_eq!(p.amount(&r), 0.0);
        assert!(!p.fading());
        let mut p = Press { rect: Some(r), over: true, up: Some(Instant::now() - FADE) };
        assert_eq!(p.amount(&r), 0.0);
        assert!(p.fading());
        assert!(!p.is_fading());
    }
}
