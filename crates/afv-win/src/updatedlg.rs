//! Update-Dialog (Design 1.9.2): eigenes dunkles Fenster mit Kopfband und Logo, Versions-Chips
//! „Installiert → Neu“, gegliederter Liste „Was ist neu“ (Neu, Verbessert, Behoben) und Fußleiste mit
//! „Beim nächsten Mal“ und „Jetzt installieren“. Modal wie ein Dialog: `show` kehrt erst nach der Wahl
//! zurück. Ohne Wahl startet die Installation nach 60 s von selbst. Zeichnet mit Direct2D wie Menü
//! und Hilfe.

use afv_core::lang::t;
use afv_core::update::{Changes, Release};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::dlgwin::{self, FOOT, Frame, HEAD, Look, SIDE, W};
use crate::gpu::theme::*;
use crate::gpu::{Font, Gpu, Rgb, hex, rect};
use crate::tip::{Target, Tip, Tips};

const LIST_MAX: f32 = 264.0;
/// Ohne Wahl wird nach so vielen Sekunden installiert.
const COUNTDOWN: u64 = 60;
const TIMER_TICK: usize = 1;
/// Fläche der Versions-Chips.
fn chip() -> Rgb {
    hex(if is_light() { 0xeef0f8 } else { 0x1c2552 })
}
/// Punktfarben der Gruppen (aus den Lamellen des Logos): Neu, Verbessert, Behoben.
/// Hell abgedunkelt, damit die Punkte auf Weiß sichtbar bleiben.
fn dot(i: usize) -> Rgb {
    hex(if is_light() { [0x1fa85f, 0x1597b5, 0xe07a1f][i] } else { [0x3ddc84, 0x22c3e6, 0xff9a3c][i] })
}

/// Zeile der Liste „Was ist neu“.
enum Row {
    Heading(String),
    Version(String),
    Group(usize, String),
    Point(String, String),
    Text(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Hot {
    Close,
    Later,
    Now,
}

struct Texts {
    title: &'static str,
    sub: &'static str,
    old: &'static str,
    new: &'static str,
    /// Satz unter den Versionen.
    sentence: &'static str,
    later: &'static str,
    now: &'static str,
    /// Mouse-Over-Informationen der beiden Knöpfe.
    later_tip: &'static str,
    now_tip: &'static str,
}

const DE: Texts = Texts {
    title: "Update bereit",
    sub: "AllroundFileViewer wurde geladen und geprüft.",
    old: "Installiert",
    new: "Neu",
    sentence: "Die Installation dauert nur einen Moment und startet von selbst.",
    later: "Später",
    now: "Jetzt installieren",
    later_tip: "Beim nächsten Beenden wirst Du wieder gefragt.",
    now_tip: "Schließt das Programm und installiert die neue Version.",
};
const EN: Texts = Texts {
    title: "Update ready",
    sub: "AllroundFileViewer has been downloaded and verified.",
    old: "Installed",
    new: "New",
    sentence: "Installing takes just a moment and starts on its own.",
    later: "Later",
    now: "Install now",
    later_tip: "You will be asked again the next time you exit.",
    now_tip: "Closes the app and installs the new version.",
};
/// Hinweis nach einem Update (einmal beim ersten Start der neuen Version).
const DE_DONE: Texts = Texts {
    title: "Update installiert",
    sub: "AllroundFileViewer ist auf dem neuesten Stand.",
    old: "Vorher",
    new: "Jetzt",
    sentence: "Das ist neu seit der vorherigen Version.",
    later: "",
    now: "OK",
    later_tip: "",
    now_tip: "",
};
const EN_DONE: Texts = Texts {
    title: "Update installed",
    sub: "AllroundFileViewer is up to date.",
    old: "Before",
    new: "Now",
    sentence: "Here is what changed since the previous version.",
    later: "",
    now: "OK",
    later_tip: "",
    now_tip: "",
};

/// Zeilen der Liste: alle Versionen über der installierten, gegliedert; ohne `changes` die Hinweise als
/// Fließtext; ohne beides leer.
fn rows(r: &Release, de: bool) -> Vec<Row> {
    let shown: Vec<_> = r.changes.iter().filter(|c| afv_core::update::is_newer(&c.version, afv_core::VERSION)).collect();
    // `changes` reicht nicht bis zur installierten Version: ältere gibt es noch. Ohne `changes_from`
    // (ältere latest.json) geschätzt: alle drei Einträge sind neuer als die installierte.
    let missing = if r.changes_from.is_empty() {
        r.changes.len() >= 3 && shown.len() == r.changes.len()
    } else {
        afv_core::update::is_newer(&r.changes_from, afv_core::VERSION)
    };
    list(&shown, r.notes_in(if de { "de" } else { "en" }), missing, de)
}

/// Gegliederte Liste der Versionen `shown` (neueste zuerst); ohne Einträge `notes` als Fließtext.
fn list(shown: &[&Changes], notes: String, missing: bool, de: bool) -> Vec<Row> {
    let mut out = vec![Row::Heading(if de { "Was ist neu" } else { "What\u{2019}s new" }.into())];
    if shown.is_empty() {
        if notes.is_empty() {
            return Vec::new();
        }
        out.push(Row::Text(notes));
        return out;
    }
    let names = if de { ["Neu", "Verbessert", "Behoben"] } else { ["New", "Improved", "Fixed"] };
    for c in shown {
        if shown.len() > 1 {
            out.push(Row::Version(format!("Version {}", c.version)));
        }
        for (g, points) in c.groups.iter().enumerate().filter(|(_, p)| !p.is_empty()) {
            out.push(Row::Group(g, names[g].into()));
            for p in points.iter().take(6) {
                let (head, rest) = p.get(de);
                let rest = if rest.is_empty() { String::new() } else { format!(" \u{2013} {rest}") };
                out.push(Row::Point(head.clone(), rest));
            }
        }
    }
    if missing {
        out.push(Row::Text(if de { "und ältere Versionen" } else { "and older versions" }.into()));
    }
    out
}

struct Dlg {
    gpu: Gpu,
    u: f32,
    t: &'static Texts,
    old: String,
    new: String,
    /// Zeilen mit Oberkante und Höhe (in Pixeln, relativ zum Listenanfang).
    rows: Vec<(Row, f32, f32)>,
    content: f32,
    /// Oberkante und Höhe des sichtbaren Listenbereichs.
    list_top: f32,
    view: f32,
    scroll: f32,
    hot: Option<Hot>,
    focus: Hot,
    /// Gedrückt gehaltener Knopf (Maus; ausgelöst wird beim Loslassen) bzw. per Eingabe- oder Leertaste.
    down: Option<Hot>,
    key: Option<VIRTUAL_KEY>,
    h: f32,
    deadline: std::time::Instant,
    /// Update bereit (Countdown, zwei Knöpfe) oder Hinweis nach dem Update (ein Knopf).
    countdown: bool,
}

impl Dlg {
    fn held(&self, b: Hot) -> f32 {
        let mouse = self.down == Some(b) && self.hot == Some(b);
        if mouse || self.key.is_some() && self.focus == b { 1.0 } else { 0.0 }
    }

    /// Verbleibende Sekunden bis zur automatischen Installation.
    fn left(&self) -> u64 {
        self.deadline.saturating_duration_since(std::time::Instant::now()).as_secs_f32().ceil() as u64
    }

    fn foot_top(&self) -> f32 {
        self.h - FOOT * self.u
    }

    fn buttons(&mut self) -> Vec<(Hot, D2D_RECT_F)> {
        let u = self.u;
        let now = if self.countdown { format!("{} (60)", self.t.now) } else { self.t.now.to_string() };
        let now_w = dlgwin::button_w(&mut self.gpu, u, &now, true);
        let y = self.foot_top() + 16.0 * u;
        let now_x = W * u - SIDE * u - now_w;
        let v = |x: f32, w: f32| rect(x, y, w, 32.0 * u);
        if !self.countdown {
            return vec![(Hot::Now, v(now_x, now_w))];
        }
        let later_w = dlgwin::button_w(&mut self.gpu, u, self.t.later, false);
        let later_x = now_x - 8.0 * u - later_w;
        vec![(Hot::Later, v(later_x, later_w)), (Hot::Now, v(now_x, now_w))]
    }

    fn hit(&mut self, x: f32, y: f32) -> Option<Hot> {
        let (cx, cy, cs) = dlgwin::close_rect(W, self.u);
        if x >= cx && x < cx + cs && y >= cy && y < cy + cs {
            return Some(Hot::Close);
        }
        self.buttons().into_iter().find(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom).map(|(h, _)| h)
    }

    fn max_scroll(&self) -> f32 {
        (self.content - self.view).max(0.0)
    }

    fn scroll_by(&mut self, d: f32) {
        self.scroll = (self.scroll + d).clamp(0.0, self.max_scroll());
    }

    /// Mouse-Over-Information eines Knopfs.
    fn tip(&mut self, h: Hot) -> Option<Target> {
        let u = self.u;
        let (r, title, text) = match h {
            Hot::Close => {
                let (x, y, s) = dlgwin::close_rect(W, u);
                (rect(x, y, s, s), t("Schließen", "Close"), "")
            }
            Hot::Later | Hot::Now => (
                self.buttons().into_iter().find(|b| b.0 == h)?.1,
                if h == Hot::Later { self.t.later } else { self.t.now },
                if h == Hot::Later { self.t.later_tip } else { self.t.now_tip },
            ),
        };
        if h == Hot::Now && text.is_empty() {
            return None;
        }
        let tip = Tip::new(title, text);
        Some(([r.left, r.top, r.right - r.left, r.bottom - r.top], if h == Hot::Close { tip } else { tip.above() }))
    }

    /// Zeilen messen (Oberkante und Höhe je Zeile, Gesamthöhe in `content`).
    fn layout(&mut self, rows: Vec<Row>) {
        let u = self.u;
        let text_w = W * u - 2.0 * SIDE * u;
        let mut y = 0.0;
        let mut first_version = true;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let (gap, h) = match &row {
                Row::Heading(_) => (0.0, 20.0 * u),
                Row::Version(_) => {
                    let g = if first_version { 8.0 } else { 12.0 };
                    first_version = false;
                    (g * u, 16.0 * u)
                }
                Row::Group(..) => (10.0 * u, 16.0 * u),
                Row::Point(a, b) => {
                    let h = self.gpu.rich(a, b, rect(0.0, 0.0, text_w - 16.0 * u, 0.0), (TEXT(), MUTED()), 14.0 * u, 20.0 * u, 2, false);
                    (4.0 * u, h + 4.0 * u)
                }
                Row::Text(s) => {
                    let h = self.gpu.measure(s, Font::new(14.0 * u).wrap(), text_w).1;
                    (8.0 * u, h.max(20.0 * u))
                }
            };
            y += gap;
            out.push((row, y, h));
            y += h;
        }
        self.content = y;
        self.rows = out;
    }

    fn render(&mut self) {
        let left = self.left();
        let u = self.u;
        let (ww, h) = (W * u, self.h);
        let close = self.held(Hot::Close);
        let g = &mut self.gpu;
        g.begin(BG());
        dlgwin::draw_head(g, W, u, self.t.title, self.t.sub, self.hot == Some(Hot::Close), close);
        // Versions-Chips.
        let top = (HEAD + 20.0) * u;
        let mut x = SIDE * u;
        // Ohne bekannte Vorversion (Update von 1.9.1 oder älter) nur der Chip der neuen Version.
        for (i, (label, ver)) in [(self.t.old, &self.old), (self.t.new, &self.new)].into_iter().enumerate().filter(|(_, (_, v))| !v.is_empty()) {
            let lw = g.measure(label, Font::new(12.0 * u), 0.0).0;
            let vw = g.measure(ver, Font::new(14.0 * u).bold(), 0.0).0;
            let cw = 12.0 * u + lw + 8.0 * u + vw + 12.0 * u;
            let r = rect(x, top, cw, 32.0 * u);
            g.round(r, 16.0 * u, chip(), 1.0);
            g.round_line(rect(x + 0.5 * u, top + 0.5 * u, cw - u, 31.0 * u), 15.5 * u, if i == 1 { ACCENT() } else { LINE() }, 1.0, u);
            g.label(label, rect(x + 12.0 * u, top, lw, 32.0 * u), MUTED(), 1.0, Font::new(12.0 * u));
            g.label(ver, rect(x + 20.0 * u + lw, top, vw, 32.0 * u), if i == 1 { ACCENT() } else { TEXT() }, 1.0, Font::new(14.0 * u).bold());
            x += cw;
            if i == 0 && !self.new.is_empty() {
                g.label("\u{2192}", rect(x + 12.0 * u, top, 16.0 * u, 32.0 * u), MUTED(), 1.0, Font::new(16.0 * u).center());
                x += 40.0 * u;
            }
        }
        g.label(self.t.sentence, rect(SIDE * u, top + 44.0 * u, ww - 2.0 * SIDE * u, 20.0 * u), MUTED(), 1.0, Font::new(14.0 * u));
        // Liste.
        if !self.rows.is_empty() {
            g.fill(rect(SIDE * u, self.list_top - 17.0 * u, ww - 2.0 * SIDE * u, u), LINE(), 1.0);
            let (lt, view, text_w) = (self.list_top, self.view, ww - 2.0 * SIDE * u);
            g.clip(rect(0.0, lt, ww, view));
            for (row, ry, rh) in &self.rows {
                let y = lt + ry - self.scroll;
                if y + rh < lt || y > lt + view {
                    continue;
                }
                let left = SIDE * u;
                match row {
                    Row::Heading(s) => g.label(s, rect(left, y, text_w, *rh), TEXT(), 1.0, Font::new(14.0 * u).bold()),
                    Row::Version(s) => g.label(s, rect(left, y, text_w, *rh), MUTED(), 1.0, Font::new(12.0 * u).bold()),
                    Row::Group(i, s) => {
                        g.round(rect(left, y + 4.0 * u, 8.0 * u, 8.0 * u), 4.0 * u, dot(*i), 1.0);
                        g.label(s, rect(left + 16.0 * u, y, text_w - 16.0 * u, *rh), MUTED(), 1.0, Font::new(12.0 * u).bold());
                    }
                    Row::Point(a, b) => {
                        g.rich(a, b, rect(left + 16.0 * u, y + 2.0 * u, text_w - 16.0 * u, *rh), (TEXT(), MUTED()), 14.0 * u, 20.0 * u, 2, true);
                    }
                    Row::Text(s) => g.label(s, rect(left, y, text_w, *rh), MUTED(), 1.0, Font::new(14.0 * u).wrap()),
                }
            }
            g.unclip();
            let max = (self.content - view).max(0.0);
            if max > 0.0 {
                let thumb = (view * view / self.content).max(24.0 * u);
                let ty = lt + (view - thumb) * self.scroll / max;
                g.round(rect(ww - 16.0 * u, ty, 4.0 * u, thumb), 2.0 * u, LINE(), 1.0);
                if self.scroll < max - 0.5 {
                    g.vgradient(rect(0.0, lt + view - 32.0 * u, ww - 20.0 * u, 32.0 * u), &[(0.0, BG(), 0.0), (1.0, BG(), 1.0)]);
                }
            }
        }
        // Fußleiste mit Knöpfen.
        let ft = h - FOOT * u;
        dlgwin::draw_foot(g, W, u, ft, h);
        // Countdown gut sichtbar: Balken in ACCENT über der Fußleiste, der bis zur Installation schrumpft.
        if self.countdown {
            let frac = (self.deadline.saturating_duration_since(std::time::Instant::now()).as_secs_f32() / COUNTDOWN as f32).clamp(0.0, 1.0);
            g.fill(rect(0.0, ft, ww * frac, 3.0 * u), ACCENT(), 1.0);
        }
        let buttons: Vec<_> = self.buttons().into_iter().map(|(b, r)| (b, r, self.held(b))).collect();
        let g = &mut self.gpu;
        for (which, r, held) in buttons {
            let main = which == Hot::Now;
            let label = if main && self.countdown { format!("{} ({left})", self.t.now) } else if main { self.t.now.to_string() } else { self.t.later.to_string() };
            let look = Look { main, hot: self.hot == Some(which), held, focus: self.focus == which, off: false };
            dlgwin::draw_button(g, u, r, &label, look, None);
        }
        g.outline(rect(0.5, 0.5, ww - 1.0, h - 1.0), LINE(), 1.0);
        let _ = g.end();
    }
}

/// Dialog zeigen und warten. Some(true) = jetzt installieren; None = Fenster ging nicht (dann den
/// einfachen Dialog nehmen).
pub fn show(owner: HWND, r: &Release) -> Option<bool> {
    let de = !afv_core::lang::english();
    run(owner, if de { &DE } else { &EN }, afv_core::VERSION.to_string(), r.version.clone(), rows(r, de), true)
}

/// Änderungen aller Versionen, die dem Programm beiliegen (dieselbe Quelle wie latest.json).
const CHANGES: &str = include_str!("../../../docs/AENDERUNGEN.json");

/// Einmal nach einem Update: was seit `from` neu ist, auch übersprungene Versionen. `from` leer =
/// Vorversion unbekannt (bis 1.9.1 wurde sie nicht gemerkt): dann nur die laufende Version.
pub fn show_installed(owner: HWND, from: &str) {
    use afv_core::update::is_newer;
    let de = !afv_core::lang::english();
    let all = afv_core::update::parse_changes(CHANGES);
    let shown: Vec<&Changes> = all
        .iter()
        .filter(|c| if from.is_empty() { c.version == afv_core::VERSION } else { is_newer(&c.version, from) && !is_newer(&c.version, afv_core::VERSION) })
        .collect();
    // Alle beiliegenden Einträge sind neuer als die Vorversion: es gab noch ältere.
    let missing = !from.is_empty() && !shown.is_empty() && shown.len() == all.len();
    let rows = list(&shown, String::new(), missing, de);
    let _ = run(owner, if de { &DE_DONE } else { &EN_DONE }, from.to_string(), afv_core::VERSION.to_string(), rows, false);
}

fn run(owner: HWND, t: &'static Texts, old: String, new: String, rows: Vec<Row>, countdown: bool) -> Option<bool> {
    let (frame, gpu) = Frame::new(owner)?;
    let (hwnd, u) = (frame.hwnd, frame.u);
    let mut d = Dlg {
        gpu,
        u,
        t,
        old,
        new,
        rows: Vec::new(),
        content: 0.0,
        list_top: 0.0,
        view: 0.0,
        scroll: 0.0,
        hot: None,
        focus: Hot::Now,
        down: None,
        key: None,
        h: 0.0,
        deadline: std::time::Instant::now() + std::time::Duration::from_secs(COUNTDOWN),
        countdown,
    };
    d.layout(rows);
    let wa = frame.work_area();
    // Höhe: Kopf, Chips, Satz, (Trenner und Liste), Fußleiste; höchstens der Arbeitsbereich.
    let max_h = (600.0 * u).min((wa.bottom - wa.top) as f32);
    let mut h = (HEAD + 20.0 + 32.0 + 12.0 + 20.0) * u;
    if !d.rows.is_empty() {
        d.list_top = h + (20.0 + 1.0 + 16.0) * u;
        // Reicht der Platz nicht, rollt die Liste früher.
        d.view = d.content.min(LIST_MAX * u).min((max_h - (20.0 + FOOT) * u - d.list_top).max(0.0));
        h = d.list_top + d.view;
    }
    d.h = (h + (20.0 + FOOT) * u).min(max_h);
    frame.show(&mut d.gpu, d.h);
    let result = unsafe {
        d.deadline = std::time::Instant::now() + std::time::Duration::from_secs(COUNTDOWN);
        if countdown {
            let _ = SetTimer(Some(hwnd), TIMER_TICK, 250, None);
        }
        d.render();
        let mut msg = MSG::default();
        let mut tips = Tips::default();
        let d3d = d.gpu.d3d.clone();
        let result = loop {
            if dlgwin::take_closed() {
                break false;
            }
            if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                PostQuitMessage(msg.wParam.0 as i32);
                break false;
            }
            let mine = msg.hwnd == hwnd;
            let (mx, my) = ((msg.lParam.0 & 0xffff) as i16 as f32, ((msg.lParam.0 >> 16) & 0xffff) as i16 as f32);
            if tips.message(hwnd, &d3d, &msg, || d.hit(mx, my).and_then(|h| d.tip(h))) {
                continue;
            }
            let mut changed = true;
            match msg.message {
                WM_MOUSEMOVE if mine => {
                    let hot = d.hit(mx, my);
                    changed = hot != d.hot;
                    d.hot = hot;
                }
                WM_NCMOUSEMOVE if mine => {
                    changed = d.hot.is_some();
                    d.hot = None;
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                WM_LBUTTONDOWN if mine => {
                    d.down = d.hit(mx, my);
                    d.hot = d.down;
                    let _ = SetCapture(hwnd);
                }
                WM_LBUTTONUP if mine => {
                    let _ = ReleaseCapture();
                    let at = d.hit(mx, my);
                    if at.is_some() && at == d.down {
                        break at == Some(Hot::Now);
                    }
                    d.down = None;
                }
                // Viermal je Sekunde: Balken und Sekunden nachführen.
                WM_TIMER if mine && msg.wParam.0 == TIMER_TICK => {
                    // Fenster gewechselt: das Loslassen der Taste kommt hier nicht mehr an.
                    if GetForegroundWindow() != hwnd {
                        d.key = None;
                    }
                    if d.countdown && d.left() == 0 {
                        break true;
                    }
                }
                WM_MOUSEWHEEL => {
                    let delta = ((msg.wParam.0 >> 16) & 0xffff) as i16 as f32;
                    d.scroll_by(-delta / 120.0 * 48.0 * u);
                }
                // Nur echte Tastendrücke: eine schon gehaltene Taste (Wiederholung) oder Alt+Enter
                // löst keinen Knopf aus.
                WM_KEYDOWN => match VIRTUAL_KEY(msg.wParam.0 as u16) {
                    VK_ESCAPE | VK_RETURN | VK_SPACE if msg.lParam.0 & (1 << 30) != 0 => changed = false,
                    VK_ESCAPE => break false,
                    // Ausgelöst wird beim Loslassen, bis dahin ist der Knopf sichtbar gedrückt.
                    k @ (VK_RETURN | VK_SPACE) => d.key = Some(k),
                    VK_TAB | VK_LEFT | VK_RIGHT if d.countdown && d.key.is_none() => d.focus = if d.focus == Hot::Now { Hot::Later } else { Hot::Now },
                    VK_UP => d.scroll_by(-20.0 * u),
                    VK_DOWN => d.scroll_by(20.0 * u),
                    VK_PRIOR => d.scroll_by(-d.view),
                    VK_NEXT => d.scroll_by(d.view),
                    VK_HOME => d.scroll = 0.0,
                    VK_END => d.scroll = d.max_scroll(),
                    _ => {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                        changed = false;
                    }
                },
                WM_SYSKEYUP => d.key = None,
                WM_KEYUP if d.key.is_some_and(|k| k.0 as usize == msg.wParam.0) => break d.focus == Hot::Now,
                _ => {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                    changed = dlgwin::take_paint();
                }
            }
            if changed {
                d.render();
            }
        };
        let _ = KillTimer(Some(hwnd), TIMER_TICK);
        let _ = ReleaseCapture();
        result
    };
    Some(result)
}
