use super::{DisplayLine, Document, Font, FontSystem, Lines, WINDOW_CHARS, movement};

/// Coordinates stay relative to a bounded shaping run until translated into viewport pixels.
pub(super) struct Segment {
    pub first: usize,
    pub end: usize,
    cell: usize,
    pub x: f64,
    pub width: f64,
}

impl Segment {
    pub fn caret(
        &self,
        doc: &Document,
        line: usize,
        col: usize,
        fonts: &FontSystem,
        font: Font,
    ) -> f64 {
        self.x + f64::from(self.display(doc, line).caret(fonts, font, col))
    }

    pub fn display(&self, doc: &Document, line: usize) -> DisplayLine {
        DisplayLine::new(doc, line, self.first, self.end, self.cell)
    }
}

#[derive(Default)]
pub(super) struct Layout {
    metrics: Option<(Font, u64, Option<f32>)>,
    version: u64,
    lines: Vec<Vec<Segment>>,
    // Includes the sentinel just past the last row.
    starts: Vec<usize>,
    pub width: f64,
}

impl Layout {
    pub fn update(
        &mut self,
        doc: &Document,
        fonts: &FontSystem,
        font: Font,
        width: f32,
        wrap: bool,
    ) {
        let limit = wrap.then_some(width);
        let metrics = Some((font, fonts.revision(), limit));
        let version = doc.history.version();
        if self.metrics == metrics && self.version == version {
            return;
        }

        if self.metrics == metrics
            && let Some(edit) = &doc.line_edit
            && edit.before == self.version
            && edit.after == version
            && self.lines.len() == doc.text.len_lines()
        {
            let segments = &mut self.lines[edit.line];
            let resume = segments
                .partition_point(|s| s.end < edit.column)
                .saturating_sub(1);
            let tail = &segments[resume];
            let origin = (tail.first, tail.cell, tail.x);
            segments.truncate(resume);
            shape_line(doc, edit.line, fonts, font, limit, origin, segments);
        } else {
            self.lines = (0..doc.text.len_lines())
                .map(|line| {
                    let mut segments = Vec::with_capacity(1);
                    shape_line(doc, line, fonts, font, limit, (0, 0, 0.0), &mut segments);
                    segments
                })
                .collect();
        }
        self.starts.clear();
        let mut rows = 0;
        self.width = 0.0;
        for line in &self.lines {
            self.starts.push(rows);
            rows += if wrap { line.len() } else { 1 };
            let last = line.last().unwrap();
            let extent = if wrap {
                line.iter().map(|s| s.width).fold(0.0, f64::max)
            } else {
                last.x + last.width
            };
            self.width = self.width.max(extent);
        }
        self.starts.push(rows);
        self.version = version;
        self.metrics = metrics;
    }

    pub fn wrap_width(&self) -> Option<f32> {
        self.metrics.and_then(|(_, _, width)| width)
    }

    pub fn rows(&self) -> usize {
        self.starts.last().copied().unwrap_or(0)
    }

    pub fn row(&self, visual: usize) -> (usize, &[Segment]) {
        let line = self.starts.partition_point(|&start| start <= visual) - 1;
        let segments = &self.lines[line];
        if self.starts[line + 1] - self.starts[line] == 1 {
            (line, segments)
        } else {
            let index = visual - self.starts[line];
            (line, &segments[index..=index])
        }
    }

    pub fn locate(&self, line: usize, col: usize, upstream: bool) -> (usize, &Segment) {
        let segments = &self.lines[line];
        let mut index = segments.partition_point(|s| s.first <= col) - 1;
        let wrapped = self.starts[line + 1] - self.starts[line] > 1;
        if wrapped && upstream && index > 0 && segments[index].first == col {
            index -= 1;
        }
        (
            self.starts[line] + if wrapped { index } else { 0 },
            &segments[index],
        )
    }

    pub fn hit(
        &self,
        doc: &Document,
        visual: usize,
        x: f64,
        fonts: &FontSystem,
        font: Font,
    ) -> (usize, Option<usize>) {
        let (line, segments) = self.row(visual);
        let index = segments.partition_point(|s| s.x <= x).saturating_sub(1);
        let segment = &segments[index];
        let col = segment
            .display(doc, line)
            .index(fonts, font, (x - segment.x) as f32);
        let pos = doc.text.line_start(line) + col;
        let pos = movement::snap_to_grapheme(&doc.text, pos);
        let trailing = col == segment.end && visual + 1 < self.starts[line + 1];
        (pos, trailing.then_some(pos))
    }
}

fn shape_line(
    doc: &Document,
    line: usize,
    fonts: &FontSystem,
    font: Font,
    limit: Option<f32>,
    (mut first, mut cell, mut x): (usize, usize, f64),
    segments: &mut Vec<Segment>,
) {
    let length = doc.text.line_len(line);
    let start = doc.text.line_start(line);

    let nominal = fonts.metrics(font).cell.max(1.0);
    let estimate = limit.map_or(WINDOW_CHARS, |w| (w / nominal).ceil() as usize + 1);
    loop {
        let mut count = estimate.clamp(1, WINDOW_CHARS).min(length - first);
        // Grow the sample for narrow glyphs. Shape at most one window at a time.
        let display = loop {
            let d = DisplayLine::new(doc, line, first, first + count, cell);
            if limit.is_none_or(|w| fonts.measure(font, &d.text) >= w)
                || count == length - first
                || count >= WINDOW_CHARS
            {
                break d;
            }
            count = (count * 2).min(length - first).min(WINDOW_CHARS);
        };
        let mut take = count;
        if let Some(w) = limit
            && fonts.measure(font, &display.text) > w
        {
            // Compare actual shaped prefixes; this also works for RTL and proportional fonts.
            let (mut low, mut high) = (0, count);
            while low + 1 < high {
                let mid = (low + high) / 2;
                if fonts.measure(font, &display.text[..display.boundaries[mid]]) <= w {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            take = low;
        }
        let mut end = first + take;
        if end < length {
            end = movement::snap_to_grapheme(&doc.text, start + end) - start;
            if end <= first {
                end = movement::next_grapheme(&doc.text, start + first) - start;
            }
        }
        let fitted = if end == first + count {
            display
        } else {
            DisplayLine::new(doc, line, first, end, cell)
        };
        let width = f64::from(fonts.measure(font, &fitted.text));
        segments.push(Segment {
            first,
            end,
            cell,
            x,
            width,
        });
        if end == length {
            break;
        }
        cell = fitted.end_cell;
        first = end;
        if limit.is_none() {
            x += width;
        }
    }
}

pub(super) struct Track {
    pub max: f64,
    length: f32,
    size: f32,
}

impl Track {
    pub fn new(length: f32, content: f64) -> Self {
        let max = (content - f64::from(length)).max(0.0);
        let size = (f64::from(length).powi(2) / content.max(1.0)) as f32;
        Self {
            max,
            length,
            size: size.max(24.0_f32.min(length / 2.0)).min(length),
        }
    }

    pub fn thumb(&self, offset: f64) -> (f32, f32) {
        let fraction = if self.max > 0.0 {
            offset / self.max
        } else {
            0.0
        };
        ((self.length - self.size) * fraction as f32, self.size)
    }

    pub fn grip(&self, pointer: f32, offset: f64) -> f32 {
        let (start, size) = self.thumb(offset);
        if (start..=start + size).contains(&pointer) {
            pointer - start
        } else {
            size / 2.0
        }
    }

    pub fn offset(&self, start: f32) -> f64 {
        f64::from((start / (self.length - self.size).max(f32::EPSILON)).clamp(0.0, 1.0)) * self.max
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winc_core::{EditKind, Selection, edit};

    #[test]
    fn reflow_preserves_graphemes_tabs_and_incremental_geometry() {
        let fonts = FontSystem::new(&cpui::FontSet::default()).unwrap();
        let font = Font::ui(16.0);
        let width = fonts.measure(font, "WWii") + 1.0;
        let mut doc = Document::default();
        doc.text = ropey::Rope::from_str(&("W中e\u{301}\t👩‍💻ii".repeat(400) + "\r\n\r\nlast"));
        let mut layout = Layout::default();
        for wrap in [true, false] {
            layout.update(&doc, &fonts, font, width, wrap);
            let length = doc.text.line_len(0);
            let mut next = 0;
            let mut cells = 0;
            for s in &layout.lines[0] {
                assert_eq!((s.first, s.cell), (next, cells));
                assert_eq!(movement::snap_to_grapheme(&doc.text, s.end), s.end);
                if wrap && s.width > f64::from(width) {
                    assert_eq!(s.end, movement::next_grapheme(&doc.text, s.first));
                }
                cells = s.display(&doc, 0).end_cell;
                next = s.end;
            }
            assert_eq!(next, length);
            let blank = layout.starts[1];
            assert_eq!(
                layout.hit(&doc, blank, 100.0, &fonts, font).0,
                doc.text.line_start(1)
            );

            let change = edit::replace_selection(
                &doc.text,
                Selection::point(length - 1),
                "中\t",
                EditKind::Other,
            );
            doc.apply(change);
            layout.update(&doc, &fonts, font, width, wrap);
            let mut fresh = Layout::default();
            fresh.update(&doc, &fonts, font, width, wrap);
            assert_eq!(layout.starts, fresh.starts);
            assert_eq!(layout.width, fresh.width);
            for (a, b) in layout.lines[0].iter().zip(&fresh.lines[0]) {
                assert_eq!(
                    (a.first, a.end, a.cell, a.x, a.width),
                    (b.first, b.end, b.cell, b.x, b.width)
                );
            }
        }
    }
}
