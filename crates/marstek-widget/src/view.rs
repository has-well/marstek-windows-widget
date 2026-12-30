//! Content of the window: where everything is and how it is drawn.

use std::{rc::Rc, time::Instant};

use jiff::civil::DateTime;
use marstek_core::{
    display::{Flow, NO_VALUE, Overview, Severity, WidgetDisplay},
    texts::{Texts, fill},
};
use windows::core::Result;

use crate::{
    canvas::{Canvas, Color, Painter, Rect, Ring, Text, TextStyle},
    chart::{Chart, ChartState},
    motion::{Easing, Motion, NORMAL, QUICK, SLOW},
    theme::{self, glyph},
};

/// Width of the window with the shadow.
pub const WIDTH: f32 = 356.0;
/// Space around the card for the shadow: left, top, right and bottom.
pub const SHADOW: [f32; 4] = [16.0, 12.0, 16.0, 20.0];

const CORNER: f32 = 20.0;
const PADDING_X: f32 = 19.0;
const PADDING_TOP: f32 = 13.0;
const PADDING_BOTTOM: f32 = 15.0;
const BUTTON: f32 = 28.0;
const RING: f32 = 112.0;
const RING_THICKNESS: f32 = 11.0;
const TILE_GAP: f32 = 8.0;
const CHART_HEIGHT: f32 = 62.0;
const LINE_HEIGHT: f32 = 16.0;
const STALE_OPACITY: f32 = 0.45;
const BAR_HEIGHT: f32 = 7.0;
const CARD_RING: f32 = 34.0;
const CARD_RING_THICKNESS: f32 = 4.5;
/// With more batteries than this their cards become lower.
const MAX_TALL_CARDS: usize = 6;

/// Parts of the window that react to the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    Refresh,
    Menu,
    Hide,
    /// A battery in the overview with its number.
    Station(u32),
    Total,
    Ring,
    Time,
    LoadTile,
    GridTile,
    SolarTile,
    ChargeChart,
    LoadChart,
    Period,
    Check,
    Footer,
}

impl Target {
    /// Whether it can be clicked.
    pub fn is_button(self) -> bool {
        matches!(self, Self::Refresh | Self::Menu | Self::Hide | Self::Station(_))
    }

    fn is_tile(self) -> bool {
        matches!(self, Self::LoadTile | Self::GridTile | Self::SolarTile)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Slot {
    TotalCharge,
    TotalLoad,
    /// Values of a battery in the overview.
    Card(u32),
    Energy,
    Status,
    Time,
    Detail,
    Load,
    Grid,
    Solar,
    Period,
    Check,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Section {
    Window,
    Overview,
    Card(u32),
    SolarTile,
    Charts,
    Period,
    Check,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Track {
    TotalPercent,
    TotalColor(u8),
    CardPercent(u32),
    CardColor(u32, u8),
    CardStatus(u32),
    CardFresh(u32),
    CardSelected(u32),
    Percent,
    RingColor(u8),
    RingLight,
    StatusColor,
    CheckColor,
    Spin,
    Reveal,
    Pulse,
    Fresh,
    Text(Slot),
    Appear(Section),
    Hover(Target),
    Press(Target),
}

/// Prepared texts and their places.
#[derive(Debug)]
struct Layout {
    height: f32,
    regions: Vec<(Target, Rect)>,
    texts: Vec<Placed>,
    status_icon: (Text, (f32, f32)),
    status_pill: Rect,
    check_icon: Option<(Text, (f32, f32))>,
    ring: Ring,
    percent_center: (f32, f32),
    overview: Option<OverviewLayout>,
}

#[derive(Debug)]
struct OverviewLayout {
    bar: Rect,
    cards: Vec<CardLayout>,
}

#[derive(Debug)]
struct CardLayout {
    id: u32,
    area: Rect,
    ring: Ring,
    icon: Text,
}

#[derive(Debug)]
struct Placed {
    text: Text,
    position: (f32, f32),
    color: Color,
    slot: Option<Slot>,
    section: Option<Section>,
    fades: bool,
}

/// The window content with its animations.
#[derive(Debug)]
pub struct View {
    canvas: Rc<Canvas>,
    display: WidgetDisplay,
    texts: &'static Texts,
    layout: Layout,
    motion: Motion<Track>,
    hovered: Option<Target>,
    pressed: Option<Target>,
    mouse: (f32, f32),
}

impl View {
    /// Prepares the first picture.
    pub fn new(
        canvas: Rc<Canvas>,
        display: WidgetDisplay,
        texts: &'static Texts,
        use_animations: bool,
        now: Instant,
    ) -> Result<Self> {
        let layout = Layout::new(&canvas, &display, texts)?;
        let mut view = Self {
            canvas,
            display,
            texts,
            layout,
            motion: Motion::new(),
            hovered: None,
            pressed: None,
            mouse: (0.0, 0.0),
        };
        view.motion.is_enabled = use_animations;
        view.aim_all(now);
        Ok(view)
    }

    /// Height of the window.
    pub fn height(&self) -> f32 {
        self.layout.height
    }

    /// Whether the next picture will be different.
    pub fn is_moving(&self, now: Instant) -> bool {
        self.motion.is_active(now)
    }

    /// Turns the refresh button around once.
    pub fn spin(&mut self, now: Instant) {
        self.motion.run(Track::Spin, 0.0, 360.0, SLOW, Easing::InOut, now);
    }

    /// Ends all animations at once, for example when nobody can see them.
    pub fn finish_animations(&mut self) {
        self.motion.finish();
    }

    /// Opacity of the whole window while it appears or disappears.
    pub fn opacity(&self, now: Instant) -> f32 {
        self.motion.value(&Track::Appear(Section::Window), 1.0, now)
    }

    /// Lets the window appear.
    pub fn appear(&mut self, now: Instant) {
        self.motion
            .run(Track::Appear(Section::Window), 0.0, 1.0, NORMAL, Easing::Out, now);
    }

    /// Lets the window disappear.
    pub fn disappear(&mut self, now: Instant) {
        self.motion
            .aim(Track::Appear(Section::Window), 0.0, QUICK, Easing::Out, now);
    }

    /// Turns animations on or off.
    pub fn set_animations(&mut self, is_on: bool) {
        self.motion.is_enabled = is_on;
    }

    /// Changes the content and starts the animations of what is different.
    pub fn show(&mut self, display: WidgetDisplay, texts: &'static Texts, now: Instant) -> Result<()> {
        if display == self.display && std::ptr::eq(texts, self.texts) {
            return Ok(());
        }
        self.layout = Layout::new(&self.canvas, &display, texts)?;
        let old = std::mem::replace(&mut self.display, display);
        self.texts = texts;
        self.start_changes(&old, now);
        self.aim_all(now);
        Ok(())
    }

    /// Moves the mouse. `None` means that it has left the window. Returns the part under it if it is another one.
    #[allow(
        clippy::option_option,
        reason = "no change and nothing under the mouse are different answers"
    )]
    pub fn move_mouse(&mut self, position: Option<(f32, f32)>, now: Instant) -> Option<Option<Target>> {
        self.mouse = position.unwrap_or((-1.0, -1.0));
        let target = position.and_then(|position| self.target_at(position));
        if target == self.hovered {
            return None;
        }
        for (target, value) in [(self.hovered, 0.0), (target, 1.0)] {
            if let Some(target) = target.filter(|target| target.is_button() || target.is_tile()) {
                let from = self.motion.value(&Track::Hover(target), 0.0, now);
                self.motion
                    .run(Track::Hover(target), from, value, QUICK, Easing::Out, now);
            }
        }
        self.hovered = target;
        Some(target)
    }

    /// Presses the mouse button. Returns whether there is something to press.
    pub fn press(&mut self, now: Instant) -> bool {
        self.pressed = self.hovered.filter(|target| target.is_button());
        if let Some(target) = self.pressed {
            self.motion
                .run(Track::Press(target), 1.0, 0.86, QUICK, Easing::Out, now);
        }
        self.pressed.is_some()
    }

    /// Releases the mouse button. Returns the button that was clicked.
    pub fn release(&mut self, now: Instant) -> Option<Target> {
        let target = self.pressed.take()?;
        let from = self.motion.value(&Track::Press(target), 1.0, now);
        self.motion
            .run(Track::Press(target), from, 1.0, QUICK, Easing::Out, now);
        (self.hovered == Some(target)).then_some(target)
    }

    /// The part under the mouse.
    pub fn hovered(&self) -> Option<Target> {
        self.hovered
    }

    /// Whether the picture follows the mouse.
    pub fn is_over_chart(&self) -> bool {
        matches!(self.hovered, Some(Target::ChargeChart | Target::LoadChart))
    }

    /// Explanation of a part of the window.
    pub fn tip(&self, target: Target) -> Option<String> {
        let tip = match target {
            Target::Refresh => self.texts.menu_refresh.to_owned(),
            Target::Menu => self.texts.menu_title.to_owned(),
            Target::Hide => self.texts.menu_hide.to_owned(),
            Target::Total => self.display.overview.as_ref()?.tip.clone(),
            Target::Station(id) => {
                let cards = &self.display.overview.as_ref()?.cards;
                let card = cards.iter().find(|card| card.id == id)?;
                format!("{}\n{}", card.name, card.status.text)
            }
            Target::Ring => fill(self.texts.gauge_tip, &[&self.display.reserve_percent.to_string()]),
            Target::Time => self.display.time_tip.clone(),
            Target::Period => self.display.period.as_ref()?.1.clone(),
            Target::Check => self.display.check.as_ref()?.1.clone(),
            Target::Footer => self.display.footer_tip.clone(),
            Target::LoadTile | Target::GridTile | Target::SolarTile | Target::ChargeChart | Target::LoadChart => {
                return None;
            }
        };
        (!tip.is_empty()).then_some(tip)
    }

    /// Draws the window.
    pub fn paint(&self, painter: &Painter<'_>, now: Instant, clock: DateTime) -> Result<()> {
        let appear = self.opacity(now);
        painter.appearing(appear, || {
            self.paint_card(painter)?;
            self.paint_buttons(painter, now)?;
            self.paint_overview(painter, now)?;
            let color = self.motion.value(&Track::StatusColor, theme::SECONDARY, now);
            painter.fill_rounded(self.layout.status_pill, 10.0, color.alpha(0.18))?;
            painter.text(&self.layout.status_icon.0, self.layout.status_icon.1, color)?;
            let fresh = self.motion.value(&Track::Fresh, 1.0, now);
            painter.faded(fresh, || {
                self.paint_ring(painter, now)?;
                self.paint_tiles(painter, now)?;
                self.paint_charts(painter, now, clock)
            })?;
            if let Some((icon, position)) = &self.layout.check_icon {
                let color = self.motion.value(&Track::CheckColor, theme::SECONDARY, now);
                painter.appearing(self.section(Section::Check, now), || {
                    painter.text(icon, *position, color)
                })?;
            }
            self.layout.texts.iter().try_for_each(|placed| {
                let mut opacity = placed
                    .slot
                    .map_or(1.0, |slot| self.motion.value(&Track::Text(slot), 1.0, now));
                if placed.fades {
                    opacity *= fresh;
                }
                let progress = placed.section.map_or(1.0, |section| self.section(section, now));
                painter.appearing(progress, || {
                    painter.faded(opacity, || painter.text(&placed.text, placed.position, placed.color))
                })
            })
        })
    }

    fn section(&self, section: Section, now: Instant) -> f32 {
        self.motion.value(&Track::Appear(section), 1.0, now)
    }

    fn target_at(&self, position: (f32, f32)) -> Option<Target> {
        self.layout
            .regions
            .iter()
            .find(|(_, area)| area.contains(position))
            .map(|(target, _)| *target)
    }

    fn area_of(&self, target: Target) -> Option<Rect> {
        self.layout
            .regions
            .iter()
            .find(|(other, _)| *other == target)
            .map(|(_, area)| *area)
    }

    fn aim_overview(&mut self, now: Instant) {
        let Some(overview) = &self.display.overview else { return };
        let motion = &mut self.motion;
        let percent = overview.charge_percent as f32;
        motion.aim(Track::TotalPercent, percent, SLOW, Easing::InOut, now);
        for (index, color) in (0..).zip(theme::ring_colors(overview.severity)) {
            motion.aim(Track::TotalColor(index), color, NORMAL, Easing::Out, now);
        }
        for card in &overview.cards {
            let id = card.id;
            let percent = card.charge_percent.unwrap_or_default() as f32;
            motion.aim(Track::CardPercent(id), percent, SLOW, Easing::InOut, now);
            for (index, color) in (0..).zip(theme::ring_colors(card.severity)) {
                motion.aim(Track::CardColor(id, index), color, NORMAL, Easing::Out, now);
            }
            let color = theme::severity_color(card.status.severity);
            motion.aim(Track::CardStatus(id), color, NORMAL, Easing::Out, now);
            let opacity = if card.is_stale { STALE_OPACITY } else { 1.0 };
            motion.aim(Track::CardFresh(id), opacity, NORMAL, Easing::Out, now);
            let selection = f32::from(u8::from(card.is_selected));
            motion.aim(Track::CardSelected(id), selection, NORMAL, Easing::Out, now);
        }
    }

    fn aim_all(&mut self, now: Instant) {
        self.aim_overview(now);
        let display = &self.display;
        for (index, color) in (0..).zip(theme::ring_colors(display.charge_severity)) {
            self.motion
                .aim(Track::RingColor(index), color, NORMAL, Easing::Out, now);
        }
        self.motion
            .aim(Track::Percent, display.charge_percent as f32, SLOW, Easing::InOut, now);
        self.motion.aim(
            Track::StatusColor,
            theme::severity_color(display.status.severity),
            NORMAL,
            Easing::Out,
            now,
        );
        if let Some((status, _)) = &display.check {
            self.motion.aim(
                Track::CheckColor,
                theme::severity_color(status.severity),
                NORMAL,
                Easing::Out,
                now,
            );
        }
        let opacity = if display.is_stale { STALE_OPACITY } else { 1.0 };
        self.motion.aim(Track::Fresh, opacity, NORMAL, Easing::Out, now);
    }

    fn start_overview_changes(&mut self, old: Option<&Overview>, now: Instant) {
        let Some(new) = &self.display.overview else { return };
        let Some(old) = old else {
            self.motion
                .run(Track::Appear(Section::Overview), 0.0, 1.0, NORMAL, Easing::Out, now);
            return;
        };
        if old.load != new.load {
            self.motion
                .run(Track::Text(Slot::TotalLoad), 0.15, 1.0, NORMAL, Easing::Out, now);
        }
        for card in &new.cards {
            let track = match old.cards.iter().find(|other| other.id == card.id) {
                None => (Track::Appear(Section::Card(card.id)), 0.0),
                Some(other) if other.load != card.load || other.charge_percent != card.charge_percent => {
                    (Track::Text(Slot::Card(card.id)), 0.15)
                }
                Some(_) => continue,
            };
            self.motion.run(track.0, track.1, 1.0, NORMAL, Easing::Out, now);
        }
    }

    fn start_changes(&mut self, old: &WidgetDisplay, now: Instant) {
        self.start_overview_changes(old.overview.as_ref(), now);
        let new = &self.display;
        let period = |display: &WidgetDisplay| display.period.as_ref().map(|(text, _)| text.clone());
        let check = |display: &WidgetDisplay| display.check.as_ref().map(|(status, _)| status.text.clone());
        let changed = [
            (Slot::Energy, old.energy != new.energy && !old.energy.is_empty()),
            (Slot::Status, old.status.text != new.status.text),
            (Slot::Time, old.time_left != new.time_left && !old.time_left.is_empty()),
            (
                Slot::Detail,
                old.time_detail != new.time_detail && !old.time_detail.is_empty(),
            ),
            (Slot::Load, old.load != new.load),
            (Slot::Grid, old.grid != new.grid),
            (Slot::Solar, old.solar != new.solar),
            (Slot::Period, old.period.is_some() && period(old) != period(new)),
            (Slot::Check, old.check.is_some() && check(old) != check(new)),
        ];
        for (slot, _) in changed.into_iter().filter(|(_, is_changed)| *is_changed) {
            self.motion.run(Track::Text(slot), 0.15, 1.0, NORMAL, Easing::Out, now);
        }
        for (section, is_new) in [
            (Section::SolarTile, new.shows_solar && !old.shows_solar),
            (Section::Charts, !new.is_compact && old.is_compact),
            (Section::Period, new.period.is_some() && old.period.is_none()),
            (Section::Check, new.check.is_some() && old.check.is_none()),
        ] {
            if is_new {
                self.motion
                    .run(Track::Appear(section), 0.0, 1.0, NORMAL, Easing::Out, now);
            }
        }
        // Runs only when there is something to see, because every picture costs processor time.
        let has_moved = (old.charge_percent - new.charge_percent).abs() > f64::EPSILON || old.flow != new.flow;
        if old.reading_time.is_some() && has_moved && new.flow != Flow::None {
            let (from, to) = if new.flow == Flow::Charging {
                (0.0, 1.0)
            } else {
                (1.0, 0.0)
            };
            self.motion.run(Track::RingLight, from, to, SLOW, Easing::InOut, now);
        }
        let is_other_battery = old.station_id != new.station_id;
        match (old.charge_points.last(), new.charge_points.last()) {
            (_, Some(_)) if is_other_battery => self.motion.run(Track::Reveal, 0.0, 1.0, SLOW, Easing::InOut, now),
            (None, Some(_)) => self.motion.run(Track::Reveal, 0.0, 1.0, SLOW, Easing::InOut, now),
            (Some(before), Some(after)) if before.time != after.time => {
                self.motion.run(Track::Pulse, 0.0, 1.0, NORMAL, Easing::Out, now);
            }
            _ => {}
        }
    }

    fn paint_card(&self, painter: &Painter<'_>) -> Result<()> {
        let [left, top, right, bottom] = SHADOW;
        let card = Rect::new(left, top, WIDTH - left - right, self.height() - top - bottom);
        painter.background((WIDTH, self.height()), |painter| {
            paint_shadow(painter, card)?;
            let points = [(card.x, card.y), (card.x + card.width * 0.6, card.bottom())];
            painter.fill_gradient(card, CORNER, points, &theme::CARD)?;
            painter.outline(card, CORNER, theme::WHITE.alpha(0.15))
        })
    }

    fn paint_buttons(&self, painter: &Painter<'_>, now: Instant) -> Result<()> {
        for (target, icon) in [
            (Target::Refresh, glyph::REFRESH),
            (Target::Menu, glyph::MENU),
            (Target::Hide, glyph::HIDE),
        ] {
            let Some(area) = self.area_of(target) else { continue };
            let hover = self.motion.value(&Track::Hover(target), 0.0, now);
            let scale = self.motion.value(&Track::Press(target), 1.0, now);
            let angle = if target == Target::Refresh {
                self.motion.value(&Track::Spin, 0.0, now)
            } else {
                0.0
            };
            let color = if self.hovered == Some(target) {
                theme::WHITE
            } else {
                theme::SECONDARY
            };
            let text = self.canvas.text(icon, theme::ICON, BUTTON)?;
            let (x, y) = area.center();
            painter.turned((x, y), 0.0, scale, || {
                painter.fill_rounded(area, 8.0, theme::WHITE.alpha(0.12 * hover))?;
                painter.turned((x, y), angle, 1.0, || {
                    painter.text(&text, (x - text.width / 2.0, y - text.height / 2.0), color)
                })
            })?;
        }
        Ok(())
    }

    /// Values of all batteries together and a card for each of them.
    fn paint_overview(&self, painter: &Painter<'_>, now: Instant) -> Result<()> {
        let Some(layout) = &self.layout.overview else {
            return Ok(());
        };
        painter.appearing(self.section(Section::Overview, now), || {
            let [start, end, track] =
                [0, 1, 2].map(|index| self.motion.value(&Track::TotalColor(index), theme::ACCENT, now));
            let percent = self.motion.value(&Track::TotalPercent, 0.0, now).clamp(0.0, 100.0);
            let bar = layout.bar;
            painter.fill_rounded(bar, bar.height / 2.0, track)?;
            let width = (bar.width * percent / 100.0).max(bar.height);
            let filled = Rect::new(bar.x, bar.y, width, bar.height);
            let ends = [(bar.x, bar.y), (filled.right(), bar.y)];
            painter.fill_gradient(filled, bar.height / 2.0, ends, &[(0.0, end), (1.0, start)])?;
            layout.cards.iter().try_for_each(|card| {
                painter.appearing(self.section(Section::Card(card.id), now), || {
                    self.paint_station(painter, card, now)
                })
            })
        })
    }

    fn paint_station(&self, painter: &Painter<'_>, card: &CardLayout, now: Instant) -> Result<()> {
        let id = card.id;
        let hover = self.motion.value(&Track::Hover(Target::Station(id)), 0.0, now);
        let selection = self.motion.value(&Track::CardSelected(id), 0.0, now);
        let background = theme::WHITE.alpha(0.035 + 0.05 * hover + 0.045 * selection);
        painter.fill_rounded(card.area, 12.0, background)?;
        if selection > 0.0 {
            painter.outline(card.area, 12.0, theme::ACCENT.alpha(0.75 * selection))?;
        }
        painter.faded(self.motion.value(&Track::CardFresh(id), 1.0, now), || {
            let [start, end, track] =
                [0, 1, 2].map(|index| self.motion.value(&Track::CardColor(id, index), theme::ACCENT, now));
            let percent = self.motion.value(&Track::CardPercent(id), 0.0, now).clamp(0.0, 100.0);
            painter.arc(card.ring, 0.0, 1.0, &[(0.0, track), (1.0, track)])?;
            painter.arc(card.ring, 0.0, percent / 100.0, &[(0.0, start), (1.0, end)])?;
            let (x, y) = card.ring.center;
            let position = (x - card.icon.width / 2.0, y - card.icon.height / 2.0);
            let color = self.motion.value(&Track::CardStatus(id), theme::SECONDARY, now);
            painter.text(&card.icon, position, color)
        })
    }

    fn paint_ring(&self, painter: &Painter<'_>, now: Instant) -> Result<()> {
        const LIGHT: f32 = 0.14;
        let ring = self.layout.ring;
        let [start, end, track] =
            [0, 1, 2].map(|index| self.motion.value(&Track::RingColor(index), theme::ACCENT, now));
        let percent = self.motion.value(&Track::Percent, 0.0, now).clamp(0.0, 100.0);
        let charge = percent / 100.0;
        painter.arc(ring, 0.0, 1.0, &[(0.0, track), (1.0, track)])?;
        painter.arc(ring, 0.0, charge, &[(0.0, start), (1.0, end)])?;

        let progress = self.motion.value(&Track::RingLight, 0.0, now);
        let length = LIGHT.min(charge / 2.0);
        let light = theme::WHITE.alpha(0.55 * (progress * std::f32::consts::PI).sin().max(0.0));
        if light.a > 0.001 {
            let from = progress * (charge - length);
            painter.arc(ring, from, from + length, &[(0.0, light), (1.0, light)])?;
        }

        let reserve = f32::from(self.display.reserve_percent) / 100.0;
        let half = RING_THICKNESS / 2.0 - 1.0;
        let (inner, outer) = (
            ring.point(ring.radius - half, reserve),
            ring.point(ring.radius + half, reserve),
        );
        painter.line(inner, outer, 2.0, theme::WHITE)?;

        let text = if self.display.reading_time.is_some() {
            format!("{percent:.0}%")
        } else {
            NO_VALUE.to_owned()
        };
        let text = self.canvas.text(&text, theme::PERCENT, RING)?;
        let (x, y) = self.layout.percent_center;
        painter.text(&text, (x - text.width / 2.0, y - text.height / 2.0), theme::TEXT)
    }

    fn paint_tiles(&self, painter: &Painter<'_>, now: Instant) -> Result<()> {
        for target in [Target::LoadTile, Target::GridTile, Target::SolarTile] {
            let Some(area) = self.area_of(target) else { continue };
            let progress = if target == Target::SolarTile {
                self.section(Section::SolarTile, now)
            } else {
                1.0
            };
            let hover = self.motion.value(&Track::Hover(target), 0.0, now);
            painter.appearing(progress, || {
                painter.fill_rounded(area, 12.0, theme::WHITE.alpha(0.059 + 0.059 * hover))
            })?;
        }
        Ok(())
    }

    fn paint_charts(&self, painter: &Painter<'_>, now: Instant, clock: DateTime) -> Result<()> {
        let charge = Chart {
            title: self.texts.charge_label,
            unit: "%",
            color: theme::CHARGE,
            maximum: Some(100.0),
            points: &self.display.charge_points,
        };
        let load = Chart {
            title: self.texts.load_label,
            unit: self.texts.watt_unit,
            color: theme::LOAD,
            maximum: None,
            points: &self.display.load_points,
        };
        painter.appearing(self.section(Section::Charts, now), || {
            for (target, chart) in [(Target::ChargeChart, charge), (Target::LoadChart, load)] {
                let Some(area) = self.area_of(target) else { continue };
                let state = ChartState {
                    reveal: self.motion.value(&Track::Reveal, 1.0, now),
                    pulse: self.motion.value(&Track::Pulse, 1.0, now),
                    cursor: (self.hovered == Some(target)).then_some(self.mouse.0),
                    now: clock,
                };
                chart.paint(&self.canvas, painter, area, state, self.texts)?;
            }
            Ok(())
        })
    }
}

impl Layout {
    fn new(canvas: &Canvas, display: &WidgetDisplay, texts: &Texts) -> Result<Self> {
        let left = SHADOW[0] + PADDING_X;
        let right = WIDTH - SHADOW[2] - PADDING_X;
        let mut builder = LayoutBuilder {
            canvas,
            texts: Vec::new(),
            regions: Vec::new(),
        };
        let mut top = SHADOW[1] + PADDING_TOP;

        builder.add_header(&display.title, left, right, top)?;
        top += BUTTON + 8.0;
        let mut overview = None;
        if let Some(content) = &display.overview {
            let (layout, bottom) = builder.add_overview(content, left, right, top)?;
            overview = Some(layout);
            top = bottom + 14.0;
        }
        let head = builder.add_summary(display, left, right, top)?;
        top += head.height + 14.0;
        top = builder.add_tiles(display, texts, left, right, top)?;
        if !display.is_compact {
            top += 14.0;
            for target in [Target::ChargeChart, Target::LoadChart] {
                builder
                    .regions
                    .push((target, Rect::new(left, top, right - left, CHART_HEIGHT)));
                top += CHART_HEIGHT + 6.0;
            }
        }
        let mut check_icon = None;
        if let Some((text, _)) = &display.period {
            top += 4.0;
            let row = Rect::new(left, top, right - left, LINE_HEIGHT);
            let icon = canvas.text(glyph::CHARGING, theme::ICON, LINE_HEIGHT)?;
            let position = (left, middle(&icon, row));
            builder.add(icon, position, theme::ACCENT, None, Some(Section::Period));
            builder.add_row(text, row, theme::TEXT, Slot::Period, Section::Period, Target::Period)?;
            top += LINE_HEIGHT;
        }
        if let Some((status, _)) = &display.check {
            top += 4.0;
            let row = Rect::new(left, top, right - left, LINE_HEIGHT);
            let icon = canvas.text(theme::status_glyph(status.icon), theme::ICON, LINE_HEIGHT)?;
            let position = (left, middle(&icon, row));
            check_icon = Some((icon, position));
            builder.add_row(
                &status.text,
                row,
                theme::SECONDARY,
                Slot::Check,
                Section::Check,
                Target::Check,
            )?;
            top += LINE_HEIGHT;
        }
        top += 8.0;
        let footer = canvas.text(&display.footer, theme::LABEL, right - left)?;
        builder.add(footer, (left, top), theme::SECONDARY, None, None);
        builder
            .regions
            .push((Target::Footer, Rect::new(left, top, right - left, LINE_HEIGHT)));
        top += LINE_HEIGHT;

        Ok(Self {
            height: top + PADDING_BOTTOM + SHADOW[3],
            regions: builder.regions,
            texts: builder.texts,
            status_icon: head.icon,
            status_pill: head.pill,
            check_icon,
            ring: head.ring,
            percent_center: head.percent_center,
            overview,
        })
    }
}

struct Summary {
    height: f32,
    icon: (Text, (f32, f32)),
    pill: Rect,
    ring: Ring,
    percent_center: (f32, f32),
}

struct LayoutBuilder<'a> {
    canvas: &'a Canvas,
    texts: Vec<Placed>,
    regions: Vec<(Target, Rect)>,
}

impl LayoutBuilder<'_> {
    fn add(&mut self, text: Text, position: (f32, f32), color: Color, slot: Option<Slot>, section: Option<Section>) {
        self.texts.push(Placed {
            text,
            position,
            color,
            slot,
            section,
            fades: false,
        });
    }

    /// Adds a text that becomes pale when the values are out of date.
    fn add_value(&mut self, text: Text, position: (f32, f32), color: Color, slot: Option<Slot>) {
        self.texts.push(Placed {
            text,
            position,
            color,
            slot,
            section: None,
            fades: true,
        });
    }

    fn add_row(
        &mut self,
        text: &str,
        row: Rect,
        color: Color,
        slot: Slot,
        section: Section,
        target: Target,
    ) -> Result<()> {
        const ICON_WIDTH: f32 = 16.0;
        let text = self.canvas.text(text, theme::LABEL, row.width - ICON_WIDTH)?;
        let position = (row.x + ICON_WIDTH, middle(&text, row));
        self.add(text, position, color, Some(slot), Some(section));
        self.regions.push((target, row));
        Ok(())
    }

    fn add_header(&mut self, title: &str, left: f32, right: f32, top: f32) -> Result<()> {
        let mut x = right + 8.0;
        for target in [Target::Hide, Target::Menu, Target::Refresh] {
            x -= BUTTON;
            self.regions.push((target, Rect::new(x, top, BUTTON, BUTTON)));
        }
        let title = self.canvas.text(title, theme::TITLE, x - left)?;
        let position = (left, middle(&title, Rect::new(left, top, 0.0, BUTTON)));
        self.add(title, position, theme::SECONDARY, None, None);
        Ok(())
    }

    /// Total values, a bar and the cards of the batteries in two columns. Returns the bottom too.
    fn add_overview(&mut self, overview: &Overview, left: f32, right: f32, top: f32) -> Result<(OverviewLayout, f32)> {
        let width = right - left;
        let section = Some(Section::Overview);
        let is_known = overview.cards.iter().any(|card| card.charge_percent.is_some());
        let charge = if is_known {
            format!("{:.0}%", overview.charge_percent)
        } else {
            NO_VALUE.to_owned()
        };
        let charge = self.canvas.text(&charge, theme::TIME, width)?;
        let energy = self.canvas.text(&overview.energy, theme::LABEL, width)?;
        let load = self.canvas.text(&overview.load, theme::VALUE, width)?;
        let icon = self.canvas.text(glyph::HOME, theme::ICON, width)?;
        let height = charge.height;
        let baseline = top + height - 3.0;
        let load_x = right - load.width;
        let (energy_position, load_position, icon_position) = (
            (left + charge.width + 8.0, baseline - energy.height),
            (load_x, baseline - load.height + 1.0),
            (load_x - icon.width - 6.0, baseline - icon.height - 1.0),
        );
        self.add(charge, (left, top), theme::TEXT, Some(Slot::TotalCharge), section);
        self.add(energy, energy_position, theme::SECONDARY, None, section);
        self.add(load, load_position, theme::TEXT, Some(Slot::TotalLoad), section);
        self.add(icon, icon_position, theme::LOAD, None, section);
        let bar = Rect::new(left, top + height + 3.0, width, BAR_HEIGHT);
        self.regions
            .push((Target::Total, Rect::new(left, top, width, height + 3.0 + BAR_HEIGHT)));

        let mut y = bar.bottom() + 11.0;
        let count = overview.cards.len();
        let card_height = if count > MAX_TALL_CARDS { 46.0 } else { 54.0 };
        let mut cards = Vec::with_capacity(count);
        for (index, card) in overview.cards.iter().enumerate() {
            let is_left = index % 2 == 0;
            let is_alone = is_left && index + 1 == count; // an odd last card takes the whole row
            let half = (width - TILE_GAP) / 2.0;
            let x = if is_left { left } else { left + half + TILE_GAP };
            let area = Rect::new(x, y, if is_alone { width } else { half }, card_height);
            let ring = Ring {
                center: (area.x + 10.0 + CARD_RING / 2.0, area.center().1),
                radius: (CARD_RING - CARD_RING_THICKNESS) / 2.0,
                thickness: CARD_RING_THICKNESS,
            };
            let text_x = area.x + 10.0 + CARD_RING + 9.0;
            let text_width = area.right() - 8.0 - text_x;
            let name = self.canvas.text(&card.name, theme::LABEL, text_width)?;
            let charge = card
                .charge_percent
                .map_or(NO_VALUE.to_owned(), |charge| format!("{charge:.0}%"));
            let values = self
                .canvas
                .text(&format!("{charge} · {}", card.load), theme::TITLE, text_width)?;
            let text_y = area.y + (card_height - name.height - 1.0 - values.height) / 2.0;
            let values_y = text_y + name.height + 1.0;
            let section = Some(Section::Card(card.id));
            self.add(name, (text_x, text_y), theme::SECONDARY, None, section);
            self.add(
                values,
                (text_x, values_y),
                theme::TEXT,
                Some(Slot::Card(card.id)),
                section,
            );
            self.regions.push((Target::Station(card.id), area));
            cards.push(CardLayout {
                id: card.id,
                area,
                ring,
                icon: self
                    .canvas
                    .text(theme::status_glyph(card.status.icon), theme::ICON, CARD_RING)?,
            });
            if !is_left || is_alone {
                y += card_height + TILE_GAP;
            }
        }
        Ok((OverviewLayout { bar, cards }, y - TILE_GAP))
    }

    /// The ring with the state and the time next to it.
    fn add_summary(&mut self, display: &WidgetDisplay, left: f32, right: f32, top: f32) -> Result<Summary> {
        const PILL_PADDING: [f32; 4] = [9.0, 4.0, 10.0, 5.0];
        const ICON_GAP: f32 = 7.0;
        let x = left + RING + 18.0;
        let width = right - x;
        let icon = self
            .canvas
            .text(theme::status_glyph(display.status.icon), theme::ICON, width)?;
        let text_x = x + PILL_PADDING[0] + icon.width + ICON_GAP;
        let status = self
            .canvas
            .text(&display.status.text, theme::STATUS, right - PILL_PADDING[2] - text_x)?;
        let time = self.canvas.text(&display.time_left, theme::TIME, width - 1.0)?;
        let detail = self.canvas.text(&display.time_detail, theme::DETAIL, width - 1.0)?;

        let pill_height = status.height + PILL_PADDING[1] + PILL_PADDING[3];
        let time_height = time.height + 1.0 + detail.height;
        let side_height = pill_height + 9.0 + time_height;
        let height = side_height.max(RING);
        let mut y = top + (height - side_height) / 2.0;
        let pill = Rect::new(x, y, text_x - x + status.width + PILL_PADDING[2], pill_height);
        let icon = (icon, (x + PILL_PADDING[0], y + PILL_PADDING[1] + 3.0));
        self.add(
            status,
            (text_x, y + PILL_PADDING[1]),
            theme::TEXT,
            Some(Slot::Status),
            None,
        );
        y += pill_height + 9.0;
        self.regions.push((Target::Time, Rect::new(x, y, width, time_height)));
        let detail_y = y + time.height + 1.0;
        self.add_value(time, (x + 1.0, y), theme::TEXT, Some(Slot::Time));
        self.add_value(detail, (x + 1.0, detail_y), theme::SECONDARY, Some(Slot::Detail));

        let area = Rect::new(left, top + (height - RING) / 2.0, RING, RING);
        self.regions.push((Target::Ring, area));
        let center = area.center();
        let energy = self.canvas.text(&display.energy, theme::LABEL, RING)?;
        let position = (center.0 - energy.width / 2.0, center.1 + 9.0);
        self.add_value(energy, position, theme::SECONDARY, Some(Slot::Energy));
        let ring = Ring {
            center,
            radius: (RING - RING_THICKNESS) / 2.0 - 1.0,
            thickness: RING_THICKNESS,
        };
        Ok(Summary {
            height,
            icon,
            pill,
            ring,
            percent_center: (center.0, center.1 - 8.0),
        })
    }

    /// Power of the load, the grid and the sun. Returns the bottom.
    fn add_tiles(&mut self, display: &WidgetDisplay, texts: &Texts, left: f32, right: f32, top: f32) -> Result<f32> {
        const PADDING: (f32, f32) = (8.0, 9.0);
        const VALUE_TOP: f32 = PADDING.1 + LINE_HEIGHT + 2.0;
        let mut tiles = vec![
            (
                Target::LoadTile,
                Slot::Load,
                glyph::HOME,
                theme::LOAD,
                texts.load_label,
                &display.load,
            ),
            (
                Target::GridTile,
                Slot::Grid,
                glyph::POWER,
                theme::GRID,
                display.grid_label,
                &display.grid,
            ),
        ];
        if display.shows_solar {
            tiles.push((
                Target::SolarTile,
                Slot::Solar,
                glyph::SUN,
                theme::SOLAR,
                texts.solar_label,
                &display.solar,
            ));
        }
        let count = tiles.len() as f32;
        let width = (right - left - TILE_GAP * (count - 1.0)) / count;
        let mut x = left;
        let mut height = 0.0_f32;
        for (target, slot, icon, color, label, value) in tiles {
            let section = (target == Target::SolarTile).then_some(Section::SolarTile);
            let inner = width - PADDING.0 - 2.0;
            let row = Rect::new(x + PADDING.0, top + PADDING.1, inner, LINE_HEIGHT);
            let icon = self.canvas.text(icon, theme::ICON, inner)?;
            let icon_width = icon.width + 4.0;
            let label = self.canvas.text(label, theme::LABEL, inner - icon_width)?;
            let value = self.canvas.text(value, theme::VALUE, inner)?;
            height = height.max(VALUE_TOP + value.height + PADDING.1);
            for (text, position, color, slot) in [
                (icon, (row.x, 0.0), color, None),
                (label, (row.x + icon_width, 0.0), theme::SECONDARY, None),
                (value, (row.x, top + VALUE_TOP), theme::TEXT, Some(slot)),
            ] {
                let y = if slot.is_some() { position.1 } else { middle(&text, row) };
                self.texts.push(Placed {
                    text,
                    position: (position.0, y),
                    color,
                    slot,
                    section,
                    fades: true,
                });
            }
            self.regions.push((target, Rect::new(x, top, width, 0.0)));
            x += width + TILE_GAP;
        }
        for (target, area) in &mut self.regions {
            if target.is_tile() {
                area.height = height;
            }
        }
        Ok(top + height)
    }
}

/// A soft shadow made of thin transparent layers.
pub fn paint_shadow(painter: &Painter<'_>, card: Rect) -> Result<()> {
    const LAYERS: u8 = 12;
    const OPACITY: f32 = 0.45;
    let mut covered = 0.0;
    for layer in 0..LAYERS {
        let distance = f32::from(LAYERS - layer);
        let progress = f32::from(layer + 1) / f32::from(LAYERS);
        // The sum of all layers grows smoothly towards the card.
        let target = OPACITY * progress * progress;
        let alpha = (target - covered) / (1.0 - covered);
        covered = target;
        let area = Rect {
            y: card.y + 4.0,
            ..card
        }
        .grown(distance);
        painter.fill_rounded(area, CORNER + distance, Color::hex(0).alpha(alpha))?;
    }
    Ok(())
}

/// A small window with an explanation.
#[derive(Debug)]
pub struct TipView {
    text: Text,
}

impl TipView {
    const PADDING: (f32, f32) = (11.0, 8.0);
    const MAX_WIDTH: f32 = 420.0;
    const STYLE: TextStyle = theme::BODY;

    /// Prepares the text.
    pub fn new(canvas: &Canvas, text: &str) -> Result<Self> {
        Ok(Self {
            text: canvas.text(text, Self::STYLE, Self::MAX_WIDTH)?,
        })
    }

    /// Width and height.
    pub fn size(&self) -> (f32, f32) {
        (
            self.text.width + 2.0 * Self::PADDING.0,
            self.text.height + 2.0 * Self::PADDING.1,
        )
    }

    /// Draws the window.
    pub fn paint(&self, painter: &Painter<'_>) -> Result<()> {
        let (width, height) = self.size();
        let area = Rect::new(0.0, 0.0, width, height);
        painter.fill_rounded(area, 8.0, theme::POPUP)?;
        painter.outline(area, 8.0, theme::POPUP_BORDER)?;
        painter.text(&self.text, Self::PADDING, theme::TEXT)
    }
}

fn middle(text: &Text, row: Rect) -> f32 {
    row.y + (row.height - text.height) / 2.0
}

/// Color of the number in the tray icon.
pub fn severity_of_tray(color: marstek_core::display::TrayColor) -> (Color, Color) {
    use marstek_core::display::TrayColor;
    match color {
        TrayColor::Gray => (Color::hex(0x5A_5A5A), theme::WHITE),
        TrayColor::Blue => (Color::hex(0x25_7DE0), theme::WHITE),
        TrayColor::Amber => (theme::severity_color(Severity::Warning), Color::hex(0)),
        TrayColor::Red => (theme::severity_color(Severity::Critical), theme::WHITE),
    }
}
