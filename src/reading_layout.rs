//! Virtual reading rows and UTF-8 byte anchors, independent of the UI.
pub struct ReadingRow {
    pub text: std::ops::Range<usize>,
    pub top: f32,
}
#[derive(Default)]
pub struct ReadingLayout {
    pub rows: Vec<ReadingRow>,
    pub height: f32,
    pub line_height: f32,
}
impl ReadingLayout {
    pub fn new(text: &str, columns: usize, line_height: f32, gap: f32) -> Self {
        let mut layout = Self {
            rows: Vec::new(),
            height: 0.0,
            line_height,
        };
        let mut start = 0;
        let mut count = 0;
        for (i, ch) in text.char_indices() {
            if ch == '\n' {
                layout.rows.push(ReadingRow {
                    text: start..i,
                    top: layout.height,
                });
                layout.height += line_height + gap;
                start = i + 1;
                count = 0;
            } else {
                if count == columns.max(1) {
                    layout.rows.push(ReadingRow {
                        text: start..i,
                        top: layout.height,
                    });
                    layout.height += line_height;
                    start = i;
                    count = 0;
                }
                count += 1;
            }
        }
        if start < text.len() {
            layout.rows.push(ReadingRow {
                text: start..text.len(),
                top: layout.height,
            });
            layout.height += line_height;
        }
        layout
    }
    pub fn anchor(&self, scroll: f32) -> (usize, f32) {
        let index = self
            .rows
            .partition_point(|row| row.top <= scroll)
            .saturating_sub(1);
        self.rows.get(index).map_or((0, 0.0), |row| {
            (
                row.text.start,
                ((scroll - row.top) / self.line_height).clamp(0.0, 1.0),
            )
        })
    }
    pub fn offset(&self, anchor: (usize, f32)) -> f32 {
        let index = self
            .rows
            .partition_point(|row| row.text.start <= anchor.0)
            .saturating_sub(1);
        self.rows
            .get(index)
            .map_or(0.0, |row| row.top + anchor.1 * self.line_height)
    }

    pub fn follow_offset(
        &self,
        spoken: std::ops::Range<usize>,
        viewport: std::ops::Range<f32>,
    ) -> Option<f32> {
        if spoken.is_empty() || self.rows.is_empty() || viewport.is_empty() {
            return None;
        }
        let top = self.offset((spoken.start, 0.0));
        let bottom = self.offset((spoken.end - 1, 0.0)) + self.line_height;
        let required = (bottom - top).min((viewport.end - viewport.start).max(0.0));
        (top < viewport.start || top + required > viewport.end).then_some(top)
    }
}
