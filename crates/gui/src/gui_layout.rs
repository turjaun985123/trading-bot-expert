//! Panel layout rectangle math for the Trading Bot Expert GUI.
//!
//! This module is a small, dependency-free geometry toolkit used to divide a
//! window into panels: splitting a rectangle into columns, rows, grids, or
//! proportional shares, applying padding/insets, intersecting and unioning
//! rectangles, and fitting content into a panel while preserving aspect
//! ratio.
//!
//! Coordinates follow the usual GUI convention: `x` grows to the right, `y`
//! grows downward, and a [`Rect`] is described by its top-left corner plus a
//! non-negative width and height. All constructors sanitize their inputs, so
//! negative sizes and non-finite values (NaN, infinity) can never produce a
//! malformed rectangle, and splitting functions handle empty or degenerate
//! inputs without panicking.

/// A 2D point in GUI coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    /// Horizontal coordinate, growing to the right.
    pub x: f32,
    /// Vertical coordinate, growing downward.
    pub y: f32,
}

impl Point {
    /// Creates a point, replacing non-finite coordinates with `0.0`.
    pub fn new(x: f32, y: f32) -> Self {
        Self {
            x: sanitize(x),
            y: sanitize(y),
        }
    }

    /// Returns this point moved by `(dx, dy)`.
    pub fn translated(self, dx: f32, dy: f32) -> Self {
        Self::new(self.x + sanitize(dx), self.y + sanitize(dy))
    }
}

/// A width/height pair, always non-negative.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size {
    /// Width in the same units as the layout coordinates.
    pub width: f32,
    /// Height in the same units as the layout coordinates.
    pub height: f32,
}

impl Size {
    /// Creates a size, clamping negative or non-finite extents to `0.0`.
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            width: sanitize_extent(width),
            height: sanitize_extent(height),
        }
    }

    /// Returns `true` when either extent is zero.
    pub fn is_empty(self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }

    /// Returns the area covered by this size.
    pub fn area(self) -> f32 {
        self.width * self.height
    }

    /// Returns the width-over-height aspect ratio, or `0.0` for empty sizes.
    pub fn aspect_ratio(self) -> f32 {
        if self.height <= 0.0 {
            0.0
        } else {
            self.width / self.height
        }
    }
}

/// Padding amounts for the four sides of a rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Insets {
    /// Space reserved on the left side.
    pub left: f32,
    /// Space reserved on the top side.
    pub top: f32,
    /// Space reserved on the right side.
    pub right: f32,
    /// Space reserved on the bottom side.
    pub bottom: f32,
}

impl Insets {
    /// Creates insets, clamping negative or non-finite values to `0.0`.
    pub fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left: sanitize_extent(left),
            top: sanitize_extent(top),
            right: sanitize_extent(right),
            bottom: sanitize_extent(bottom),
        }
    }

    /// Creates insets with the same amount on every side.
    pub fn uniform(amount: f32) -> Self {
        Self::new(amount, amount, amount, amount)
    }

    /// Creates insets from a horizontal and a vertical amount.
    pub fn symmetric(horizontal: f32, vertical: f32) -> Self {
        Self::new(horizontal, vertical, horizontal, vertical)
    }

    /// Returns the total horizontal space consumed (`left + right`).
    pub fn horizontal_total(self) -> f32 {
        self.left + self.right
    }

    /// Returns the total vertical space consumed (`top + bottom`).
    pub fn vertical_total(self) -> f32 {
        self.top + self.bottom
    }
}

/// The axis along which a rectangle is split into a sequence of panels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Axis {
    /// Panels are laid out left to right, dividing the width.
    #[default]
    Horizontal,
    /// Panels are laid out top to bottom, dividing the height.
    Vertical,
}

/// An axis-aligned rectangle: top-left corner plus non-negative size.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    /// X coordinate of the left edge.
    pub x: f32,
    /// Y coordinate of the top edge.
    pub y: f32,
    /// Width, never negative.
    pub width: f32,
    /// Height, never negative.
    pub height: f32,
}

impl Rect {
    /// Creates a rectangle, sanitizing every component.
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x: sanitize(x),
            y: sanitize(y),
            width: sanitize_extent(width),
            height: sanitize_extent(height),
        }
    }

    /// Creates a rectangle from a top-left point and a size.
    pub fn from_point_size(origin: Point, size: Size) -> Self {
        Self::new(origin.x, origin.y, size.width, size.height)
    }

    /// Creates the smallest rectangle spanning two corner points.
    pub fn from_corners(a: Point, b: Point) -> Self {
        let x = a.x.min(b.x);
        let y = a.y.min(b.y);
        Self::new(x, y, (a.x - b.x).abs(), (a.y - b.y).abs())
    }

    /// Returns the top-left corner.
    pub fn origin(self) -> Point {
        Point::new(self.x, self.y)
    }

    /// Returns the size of this rectangle.
    pub fn size(self) -> Size {
        Size::new(self.width, self.height)
    }

    /// Returns the x coordinate of the right edge.
    pub fn right(self) -> f32 {
        self.x + self.width
    }

    /// Returns the y coordinate of the bottom edge.
    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    /// Returns the center point.
    pub fn center(self) -> Point {
        Point::new(self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// Returns the covered area.
    pub fn area(self) -> f32 {
        self.width * self.height
    }

    /// Returns `true` when the rectangle covers no area.
    pub fn is_empty(self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }

    /// Returns `true` when `point` lies inside, treating the right and
    /// bottom edges as exclusive so adjacent panels never both claim a
    /// shared border point.
    pub fn contains_point(self, point: Point) -> bool {
        point.x >= self.x && point.x < self.right() && point.y >= self.y && point.y < self.bottom()
    }

    /// Returns `true` when `other` lies entirely within this rectangle.
    pub fn contains_rect(self, other: Rect) -> bool {
        other.x >= self.x
            && other.y >= self.y
            && other.right() <= self.right()
            && other.bottom() <= self.bottom()
    }

    /// Returns `true` when the two rectangles overlap with positive area.
    pub fn intersects(self, other: Rect) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    /// Returns the overlapping region, or `None` when there is no overlap.
    pub fn intersection(self, other: Rect) -> Option<Rect> {
        if !self.intersects(other) {
            return None;
        }
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        Some(Rect::new(x, y, right - x, bottom - y))
    }

    /// Returns the smallest rectangle containing both rectangles.
    pub fn union(self, other: Rect) -> Rect {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let right = self.right().max(other.right());
        let bottom = self.bottom().max(other.bottom());
        Rect::new(x, y, right - x, bottom - y)
    }

    /// Returns this rectangle moved by `(dx, dy)`.
    pub fn translated(self, dx: f32, dy: f32) -> Rect {
        Rect::new(
            self.x + sanitize(dx),
            self.y + sanitize(dy),
            self.width,
            self.height,
        )
    }

    /// Returns this rectangle shrunk by `insets` on each side. If the insets
    /// exceed the size, the result collapses to zero size at the inset
    /// origin instead of going negative.
    pub fn inset(self, insets: Insets) -> Rect {
        let width = (self.width - insets.horizontal_total()).max(0.0);
        let height = (self.height - insets.vertical_total()).max(0.0);
        Rect::new(self.x + insets.left, self.y + insets.top, width, height)
    }

    /// Returns this rectangle grown by `amount` on every side.
    pub fn inflated(self, amount: f32) -> Rect {
        let amount = sanitize(amount);
        Rect::new(
            self.x - amount,
            self.y - amount,
            self.width + 2.0 * amount,
            self.height + 2.0 * amount,
        )
    }

    /// Moves this rectangle the minimum distance needed to lie inside
    /// `bounds`. A rectangle larger than `bounds` is pinned to the bounds'
    /// top-left corner (its size is left unchanged).
    pub fn clamped_inside(self, bounds: Rect) -> Rect {
        let max_x = (bounds.right() - self.width).max(bounds.x);
        let max_y = (bounds.bottom() - self.height).max(bounds.y);
        Rect::new(
            self.x.clamp(bounds.x, max_x),
            self.y.clamp(bounds.y, max_y),
            self.width,
            self.height,
        )
    }

    /// Splits into a left and right part; `ratio` (clamped to `0.0..=1.0`)
    /// is the fraction of the width given to the left part.
    pub fn split_horizontal(self, ratio: f32) -> (Rect, Rect) {
        let ratio = clamp_ratio(ratio);
        let left_width = self.width * ratio;
        let left = Rect::new(self.x, self.y, left_width, self.height);
        let right = Rect::new(
            self.x + left_width,
            self.y,
            self.width - left_width,
            self.height,
        );
        (left, right)
    }

    /// Splits into a top and bottom part; `ratio` (clamped to `0.0..=1.0`)
    /// is the fraction of the height given to the top part.
    pub fn split_vertical(self, ratio: f32) -> (Rect, Rect) {
        let ratio = clamp_ratio(ratio);
        let top_height = self.height * ratio;
        let top = Rect::new(self.x, self.y, self.width, top_height);
        let bottom = Rect::new(
            self.x,
            self.y + top_height,
            self.width,
            self.height - top_height,
        );
        (top, bottom)
    }

    /// Splits along `axis`, reserving `gap` units between the two parts.
    /// The gap is taken out of the available extent before `ratio` is
    /// applied, and is clamped so it never exceeds the extent.
    pub fn split_with_gap(self, axis: Axis, ratio: f32, gap: f32) -> (Rect, Rect) {
        let gap = sanitize_extent(gap);
        match axis {
            Axis::Horizontal => {
                let gap = gap.min(self.width);
                let available = self.width - gap;
                let left_width = available * clamp_ratio(ratio);
                let left = Rect::new(self.x, self.y, left_width, self.height);
                let right = Rect::new(
                    self.x + left_width + gap,
                    self.y,
                    available - left_width,
                    self.height,
                );
                (left, right)
            }
            Axis::Vertical => {
                let gap = gap.min(self.height);
                let available = self.height - gap;
                let top_height = available * clamp_ratio(ratio);
                let top = Rect::new(self.x, self.y, self.width, top_height);
                let bottom = Rect::new(
                    self.x,
                    self.y + top_height + gap,
                    self.width,
                    available - top_height,
                );
                (top, bottom)
            }
        }
    }

    /// Divides the rectangle into `count` equal columns separated by `gap`.
    /// Returns an empty vector when `count` is zero. If the gaps alone would
    /// overflow the width, column widths collapse to zero rather than going
    /// negative.
    pub fn columns(self, count: usize, gap: f32) -> Vec<Rect> {
        self.split_equal(Axis::Horizontal, count, gap)
    }

    /// Divides the rectangle into `count` equal rows separated by `gap`.
    /// Returns an empty vector when `count` is zero.
    pub fn rows(self, count: usize, gap: f32) -> Vec<Rect> {
        self.split_equal(Axis::Vertical, count, gap)
    }

    /// Divides the rectangle into `count` equal parts along `axis`,
    /// separated by `gap`.
    pub fn split_equal(self, axis: Axis, count: usize, gap: f32) -> Vec<Rect> {
        if count == 0 {
            return Vec::new();
        }
        let weights = vec![1.0_f32; count];
        self.split_proportional(axis, &weights, gap)
    }

    /// Divides the rectangle along `axis` in proportion to `weights`,
    /// separated by `gap`. Non-positive or non-finite weights count as zero;
    /// if every weight is zero the space is divided equally. An empty
    /// `weights` slice yields an empty vector. The last part absorbs any
    /// floating-point remainder so the parts always end flush with the
    /// rectangle's far edge.
    pub fn split_proportional(self, axis: Axis, weights: &[f32], gap: f32) -> Vec<Rect> {
        if weights.is_empty() {
            return Vec::new();
        }
        let count = weights.len();
        let extent = match axis {
            Axis::Horizontal => self.width,
            Axis::Vertical => self.height,
        };
        let gap = sanitize_extent(gap);
        let gap_count = count.saturating_sub(1) as f32;
        let total_gap = (gap * gap_count).min(extent);
        let available = (extent - total_gap).max(0.0);
        let effective_gap = if gap_count > 0.0 {
            total_gap / gap_count
        } else {
            0.0
        };

        let cleaned: Vec<f32> = weights.iter().map(|w| sanitize_extent(*w)).collect();
        let total_weight: f32 = cleaned.iter().sum();
        let shares: Vec<f32> = if total_weight > 0.0 {
            cleaned
                .iter()
                .map(|w| available * w / total_weight)
                .collect()
        } else {
            vec![available / count as f32; count]
        };

        let mut parts = Vec::with_capacity(count);
        let mut cursor = match axis {
            Axis::Horizontal => self.x,
            Axis::Vertical => self.y,
        };
        for (index, share) in shares.iter().enumerate() {
            let is_last = index + 1 == count;
            let part_extent = if is_last {
                let end = match axis {
                    Axis::Horizontal => self.right(),
                    Axis::Vertical => self.bottom(),
                };
                (end - cursor).max(0.0)
            } else {
                *share
            };
            let part = match axis {
                Axis::Horizontal => Rect::new(cursor, self.y, part_extent, self.height),
                Axis::Vertical => Rect::new(self.x, cursor, self.width, part_extent),
            };
            parts.push(part);
            cursor += part_extent + effective_gap;
        }
        parts
    }

    /// Divides the rectangle into a `cols` by `rows` grid separated by
    /// `gap`, returned in row-major order. Returns an empty vector when
    /// either dimension is zero.
    pub fn grid(self, cols: usize, rows: usize, gap: f32) -> Vec<Rect> {
        if cols == 0 || rows == 0 {
            return Vec::new();
        }
        let mut cells = Vec::with_capacity(cols.saturating_mul(rows));
        for row_rect in self.rows(rows, gap) {
            cells.extend(row_rect.columns(cols, gap));
        }
        cells
    }

    /// Returns the largest rectangle with `content`'s aspect ratio that fits
    /// inside this rectangle, centered (letterboxing). Empty content yields
    /// a zero-size rectangle at the center.
    pub fn fit_centered(self, content: Size) -> Rect {
        if content.is_empty() || self.is_empty() {
            let center = self.center();
            return Rect::new(center.x, center.y, 0.0, 0.0);
        }
        let scale = (self.width / content.width).min(self.height / content.height);
        let width = content.width * scale;
        let height = content.height * scale;
        Rect::new(
            self.x + (self.width - width) / 2.0,
            self.y + (self.height - height) / 2.0,
            width,
            height,
        )
    }

    /// Returns the smallest rectangle with `content`'s aspect ratio that
    /// covers this rectangle, centered; it may extend beyond the bounds.
    /// Empty content yields this rectangle unchanged.
    pub fn fill_centered(self, content: Size) -> Rect {
        if content.is_empty() || self.is_empty() {
            return self;
        }
        let scale = (self.width / content.width).max(self.height / content.height);
        let width = content.width * scale;
        let height = content.height * scale;
        Rect::new(
            self.x + (self.width - width) / 2.0,
            self.y + (self.height - height) / 2.0,
            width,
            height,
        )
    }
}

/// Returns `value` unchanged when finite, otherwise `0.0`.
pub fn sanitize(value: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

/// Returns `value` clamped to be finite and non-negative.
pub fn sanitize_extent(value: f32) -> f32 {
    sanitize(value).max(0.0)
}

/// Clamps a split ratio into `0.0..=1.0`, treating non-finite input as `0.5`.
pub fn clamp_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-4;

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < EPS,
            "expected {expected}, got {actual}"
        );
    }

    fn assert_rect_close(actual: Rect, x: f32, y: f32, width: f32, height: f32) {
        assert_close(actual.x, x);
        assert_close(actual.y, y);
        assert_close(actual.width, width);
        assert_close(actual.height, height);
    }

    #[test]
    fn constructors_sanitize_bad_input() {
        let rect = Rect::new(f32::NAN, f32::INFINITY, -10.0, 50.0);
        assert_rect_close(rect, 0.0, 0.0, 0.0, 50.0);
        assert!(rect.is_empty());
        let size = Size::new(-1.0, f32::NAN);
        assert_close(size.area(), 0.0);
        assert_close(size.aspect_ratio(), 0.0);
    }

    #[test]
    fn split_horizontal_and_vertical_partition_the_rect() {
        let rect = Rect::new(10.0, 20.0, 200.0, 100.0);
        let (left, right) = rect.split_horizontal(0.25);
        assert_rect_close(left, 10.0, 20.0, 50.0, 100.0);
        assert_rect_close(right, 60.0, 20.0, 150.0, 100.0);
        assert_close(left.width + right.width, rect.width);

        let (top, bottom) = rect.split_vertical(2.0);
        assert_rect_close(top, 10.0, 20.0, 200.0, 100.0);
        assert_rect_close(bottom, 10.0, 120.0, 200.0, 0.0);
    }

    #[test]
    fn split_with_gap_reserves_the_gap() {
        let rect = Rect::new(0.0, 0.0, 110.0, 40.0);
        let (left, right) = rect.split_with_gap(Axis::Horizontal, 0.5, 10.0);
        assert_rect_close(left, 0.0, 0.0, 50.0, 40.0);
        assert_rect_close(right, 60.0, 0.0, 50.0, 40.0);
        assert_close(right.right(), rect.right());
    }

    #[test]
    fn columns_rows_and_grid_cover_the_rect() {
        let rect = Rect::new(0.0, 0.0, 320.0, 200.0);
        let columns = rect.columns(3, 10.0);
        assert_eq!(columns.len(), 3);
        assert_close(columns[0].width, 100.0);
        assert_close(columns[2].right(), 320.0);
        assert!(rect.columns(0, 10.0).is_empty());
        assert!(rect.rows(0, 10.0).is_empty());

        let cells = rect.grid(2, 2, 0.0);
        assert_eq!(cells.len(), 4);
        assert_rect_close(cells[3], 160.0, 100.0, 160.0, 100.0);
        assert!(rect.grid(0, 2, 0.0).is_empty());
    }

    #[test]
    fn proportional_split_honors_weights_and_fallbacks() {
        let rect = Rect::new(0.0, 0.0, 400.0, 50.0);
        let parts = rect.split_proportional(Axis::Horizontal, &[1.0, 3.0], 0.0);
        assert_eq!(parts.len(), 2);
        assert_close(parts[0].width, 100.0);
        assert_close(parts[1].width, 300.0);

        let equal = rect.split_proportional(Axis::Vertical, &[0.0, -1.0], 0.0);
        assert_close(equal[0].height, 25.0);
        assert_close(equal[1].height, 25.0);
        assert!(rect
            .split_proportional(Axis::Horizontal, &[], 0.0)
            .is_empty());
    }

    #[test]
    fn inset_intersection_union_and_containment() {
        let rect = Rect::new(0.0, 0.0, 100.0, 80.0);
        let padded = rect.inset(Insets::uniform(10.0));
        assert_rect_close(padded, 10.0, 10.0, 80.0, 60.0);
        assert!(rect.contains_rect(padded));
        assert!(rect.contains_point(Point::new(99.0, 79.0)));
        assert!(!rect.contains_point(Point::new(100.0, 40.0)));

        let other = Rect::new(50.0, 40.0, 100.0, 80.0);
        let overlap = rect.intersection(other).expect("rectangles overlap");
        assert_rect_close(overlap, 50.0, 40.0, 50.0, 40.0);
        assert_rect_close(rect.union(other), 0.0, 0.0, 150.0, 120.0);
        assert!(rect
            .intersection(Rect::new(500.0, 0.0, 10.0, 10.0))
            .is_none());

        let collapsed = rect.inset(Insets::uniform(1000.0));
        assert!(collapsed.is_empty());
    }

    #[test]
    fn clamp_and_aspect_fit() {
        let bounds = Rect::new(0.0, 0.0, 800.0, 600.0);
        let panel = Rect::new(750.0, -20.0, 200.0, 100.0).clamped_inside(bounds);
        assert_rect_close(panel, 600.0, 0.0, 200.0, 100.0);

        let fitted = bounds.fit_centered(Size::new(16.0, 9.0));
        assert_close(fitted.width, 800.0);
        assert_close(fitted.height, 450.0);
        assert_close(fitted.y, 75.0);
        assert!(bounds.contains_rect(fitted));

        let filled = bounds.fill_centered(Size::new(16.0, 9.0));
        assert_close(filled.height, 600.0);
        assert!(filled.width > bounds.width);

        let empty_fit = bounds.fit_centered(Size::new(0.0, 0.0));
        assert!(empty_fit.is_empty());
    }
}
