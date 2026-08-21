use crate::milgraphics::Cp;
use euclid::{Point2D, Rect, Size2D, UnknownUnit};

type EuclidRect = Rect<f64, UnknownUnit>;

#[derive(Debug, Clone, Copy)]
pub struct BBox(EuclidRect);

impl BBox {
    pub fn new(x1: f64, y1: f64, x2: f64, y2: f64) -> Self {
        let (min_x, max_x) = if x1 <= x2 { (x1, x2) } else { (x2, x1) };
        let (min_y, max_y) = if y1 <= y2 { (y1, y2) } else { (y2, y1) };
        BBox(Rect::new(
            Point2D::new(min_x, min_y),
            Size2D::new(max_x - min_x, max_y - min_y),
        ))
    }

    pub fn empty() -> Self {
        BBox(Rect::new(
            Point2D::new(f64::INFINITY, f64::INFINITY),
            Size2D::new(0.0, 0.0),
        ))
    }

    pub fn x1(&self) -> f64 {
        self.0.origin.x
    }

    pub fn y1(&self) -> f64 {
        self.0.origin.y
    }

    pub fn x2(&self) -> f64 {
        self.0.origin.x + self.0.size.width
    }

    pub fn y2(&self) -> f64 {
        self.0.origin.y + self.0.size.height
    }

    pub fn width(&self) -> f64 {
        self.0.size.width
    }

    pub fn height(&self) -> f64 {
        self.0.size.height
    }

    pub fn is_empty(&self) -> bool {
        self.is_uninitialized()
    }

    pub fn expand(&mut self, x: f64, y: f64) {
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        // A box containing one point has zero area, but it is initialized.
        if self.is_uninitialized() {
            *self = BBox::new(x, y, x, y);
            return;
        }
        if x < self.x1() {
            *self = BBox::new(x, self.y1(), self.x2(), self.y2());
        }
        if y < self.y1() {
            *self = BBox::new(self.x1(), y, self.x2(), self.y2());
        }
        if x > self.x2() {
            *self = BBox::new(self.x1(), self.y1(), x, self.y2());
        }
        if y > self.y2() {
            *self = BBox::new(self.x1(), self.y1(), self.x2(), y);
        }
    }

    pub fn expand_pts(&mut self, pts: &[Cp]) {
        for p in pts {
            self.expand(p.x, p.y);
        }
    }

    pub fn pad(&mut self, amount: f64) {
        if self.is_empty() || !amount.is_finite() {
            return;
        }
        *self = BBox::new(
            self.x1() - amount,
            self.y1() - amount,
            self.x2() + amount,
            self.y2() + amount,
        );
    }

    pub fn merge(&mut self, other: &BBox) {
        if other.is_empty() {
            return;
        }
        self.expand(other.x1(), other.y1());
        self.expand(other.x2(), other.y2());
    }

    fn is_uninitialized(&self) -> bool {
        !self.x1().is_finite() || !self.y1().is_finite()
    }

    pub fn extend(&mut self, x1: Option<f64>, y1: Option<f64>, x2: Option<f64>, y2: Option<f64>) {
        let mut cx1 = if self.is_empty() {
            f64::INFINITY
        } else {
            self.x1()
        };
        let mut cy1 = if self.is_empty() {
            f64::INFINITY
        } else {
            self.y1()
        };
        let mut cx2 = if self.is_empty() {
            f64::NEG_INFINITY
        } else {
            self.x2()
        };
        let mut cy2 = if self.is_empty() {
            f64::NEG_INFINITY
        } else {
            self.y2()
        };

        if let Some(v) = x1
            && v < cx1
        {
            cx1 = v;
        }
        if let Some(v) = y1
            && v < cy1
        {
            cy1 = v;
        }
        if let Some(v) = x2
            && v > cx2
        {
            cx2 = v;
        }
        if let Some(v) = y2
            && v > cy2
        {
            cy2 = v;
        }

        if cx1.is_infinite() || cy1.is_infinite() || cx1 > cx2 || cy1 > cy2 {
            *self = BBox::empty();
        } else {
            *self = BBox::new(cx1, cy1, cx2, cy2);
        }
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        if self.is_empty() {
            return false;
        }
        x >= self.x1() && x <= self.x2() && y >= self.y1() && y <= self.y2()
    }

    pub fn intersects(&self, other: &BBox) -> bool {
        if self.is_empty() || other.is_empty() {
            return false;
        }
        !(self.x2() < other.x1()
            || self.x1() > other.x2()
            || self.y2() < other.y1()
            || self.y1() > other.y2())
    }

    pub fn to_euclid(self) -> EuclidRect {
        self.0
    }

    pub fn from_euclid(r: EuclidRect) -> Self {
        BBox(r)
    }
}

impl Default for BBox {
    fn default() -> Self {
        BBox::empty()
    }
}

impl From<EuclidRect> for BBox {
    fn from(r: EuclidRect) -> Self {
        BBox(r)
    }
}

impl From<BBox> for EuclidRect {
    fn from(b: BBox) -> Self {
        b.0
    }
}
