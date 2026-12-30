//! A small line chart of the last hours.

use jiff::{SignedDuration, civil::DateTime};
use marstek_core::{
    clock::{elapsed, elapsed_hours},
    display::ChartPoint,
    format,
    texts::{Texts, fill},
};
use windows::core::Result;

use crate::{
    canvas::{Canvas, Color, Painter, Rect},
    theme,
};

const PLOT_TOP: f32 = 18.0;
const PLOT_MARGIN: f32 = 5.0;
const MARKER_RADIUS: f32 = 5.0;
const PULSE_RADIUS: f32 = 9.0;
const MAX_GAP: SignedDuration = SignedDuration::from_mins(15);
const HOUR_SCALES: [u32; 4] = [1, 3, 6, 12];
const VALUE_SCALES: [f64; 10] = [50.0, 100.0, 200.0, 300.0, 500.0, 800.0, 1000.0, 1500.0, 2000.0, 3000.0];

/// What to draw.
#[derive(Debug, Clone, Copy)]
pub struct Chart<'a> {
    pub title: &'a str,
    pub unit: &'a str,
    pub color: Color,
    /// Upper end of the scale, chosen from the data if not given.
    pub maximum: Option<f64>,
    pub points: &'a [ChartPoint],
}

/// State of the animations and the mouse.
#[derive(Debug, Clone, Copy)]
pub struct ChartState {
    /// Share of the line that is visible.
    pub reveal: f32,
    /// Progress of the circle around the last point.
    pub pulse: f32,
    /// Position of the mouse over the chart.
    pub cursor: Option<f32>,
    pub now: DateTime,
}

#[derive(Debug, Clone, Copy)]
struct Scale {
    area: Rect,
    start: DateTime,
    hours: u32,
    maximum: f64,
}

impl Scale {
    fn new(area: Rect, chart: &Chart<'_>, now: DateTime) -> Self {
        let age = chart.points.first().map_or(0.0, |point| elapsed_hours(point.time, now));
        let hours = HOUR_SCALES
            .into_iter()
            .find(|hours| f64::from(*hours) >= age)
            .unwrap_or(HOUR_SCALES[3]);
        let maximum = chart.maximum.unwrap_or_else(|| {
            let highest = chart.points.iter().map(|point| point.value).fold(0.0, f64::max);
            VALUE_SCALES
                .into_iter()
                .find(|scale| *scale >= highest)
                .unwrap_or((highest / 1000.0).ceil() * 1000.0)
        });
        Self {
            area,
            start: now.saturating_sub(SignedDuration::from_hours(hours.into())),
            hours,
            maximum,
        }
    }

    fn bottom(&self) -> f32 {
        self.area.bottom() - PLOT_MARGIN
    }

    fn point(&self, point: &ChartPoint) -> (f32, f32) {
        let across = (elapsed_hours(self.start, point.time) / f64::from(self.hours)) as f32;
        let up = (point.value / self.maximum).clamp(0.0, 1.0) as f32;
        let top = self.area.y + PLOT_TOP;
        (
            self.area.x + across * (self.area.width - PLOT_MARGIN),
            self.bottom() - up * (self.bottom() - top),
        )
    }
}

impl Chart<'_> {
    /// Draws the chart into a rectangle.
    pub fn paint(
        &self,
        canvas: &Canvas,
        painter: &Painter<'_>,
        area: Rect,
        state: ChartState,
        texts: &Texts,
    ) -> Result<()> {
        let scale = Scale::new(area, self, state.now);
        let title = if scale.hours == 1 {
            fill(texts.chart_last_hour, &[self.title])
        } else {
            fill(texts.chart_last_hours, &[self.title, &scale.hours.to_string()])
        };
        painter.text(
            &canvas.text(&title, theme::LABEL, area.width)?,
            (area.x, area.y),
            theme::SECONDARY,
        )?;
        let info = |text: &str, color| {
            let text = canvas.text(text, theme::LABEL, area.width)?;
            painter.text(&text, (area.right() - text.width, area.y), color)
        };

        let axis = scale.bottom() + 0.5;
        painter.line((area.x, axis), (area.right(), axis), 1.0, theme::AXIS)?;
        let Some(last) = self.points.last() else {
            return info(texts.chart_no_data, theme::SECONDARY);
        };
        let visible = Rect {
            width: area.width * state.reveal,
            ..area
        };
        painter.clipped(visible.grown(1.0), || self.paint_line(painter, &scale))?;

        let nearest = state.cursor.and_then(|x| {
            let distance = |point: &ChartPoint| (scale.point(point).0 - x).abs();
            self.points.iter().min_by(|a, b| distance(a).total_cmp(&distance(b)))
        });
        if let Some(point) = nearest {
            let marker = scale.point(point);
            painter.line(
                (marker.0, area.y + PLOT_TOP),
                (marker.0, scale.bottom()),
                1.0,
                theme::SECONDARY,
            )?;
            self.paint_marker(painter, marker)?;
            let text = format!(
                "{}  {} {}",
                format::time(point.time),
                format::number(point.value),
                self.unit
            );
            return info(&text, theme::TEXT);
        }
        if state.reveal >= 1.0 {
            let marker = scale.point(last);
            if state.pulse < 1.0 {
                let radius = MARKER_RADIUS + PULSE_RADIUS * state.pulse;
                painter.circle(marker, radius, self.color.alpha(0.5 * (1.0 - state.pulse)))?;
            }
            self.paint_marker(painter, marker)?;
        }
        info(
            &fill(texts.chart_scale, &[&format::number(scale.maximum), self.unit]),
            theme::SECONDARY,
        )
    }

    fn paint_line(&self, painter: &Painter<'_>, scale: &Scale) -> Result<()> {
        let stops = [(0.0, self.color.alpha(0.33)), (1.0, self.color.alpha(0.0))];
        for segment in self.points.chunk_by(|a, b| elapsed(a.time, b.time) <= MAX_GAP) {
            let line: Vec<_> = segment.iter().map(|point| scale.point(point)).collect();
            let (first, last) = (line[0].0, line[line.len() - 1].0);
            let mut outline = vec![(first, scale.bottom())];
            outline.extend(&line);
            outline.push((last, scale.bottom()));
            painter.area(&outline, scale.area.y + PLOT_TOP, scale.bottom(), &stops)?;
            painter.polyline(&line, 2.0, self.color)?;
        }
        Ok(())
    }

    fn paint_marker(&self, painter: &Painter<'_>, center: (f32, f32)) -> Result<()> {
        painter.circle(center, MARKER_RADIUS + 1.0, theme::MARKER_BORDER)?;
        painter.circle(center, MARKER_RADIUS - 1.0, self.color)
    }
}
