#[derive(Debug, Clone, Copy)]
pub struct BBox {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

// TODO:: Use genric bbox for milsymbol and milgraphics
impl BBox {
    pub fn empty() -> Self {
        Self {
            x1: f64::INFINITY,
            y1: f64::INFINITY,
            x2: f64::NEG_INFINITY,
            y2: f64::NEG_INFINITY,
        }
    }

    pub fn new(x1: f64, y1: f64, x2: f64, y2: f64) -> Self {
        Self { x1, y1, x2, y2 }
    }

    pub fn width(&self) -> f64 {
        self.x2 - self.x1
    }
    pub fn height(&self) -> f64 {
        self.y2 - self.y1
    }

    pub fn is_empty(&self) -> bool {
        self.x1 == f64::INFINITY
    }

    pub fn expand(&mut self, x: f64, y: f64) {
        if x < self.x1 {
            self.x1 = x;
        }
        if y < self.y1 {
            self.y1 = y;
        }
        if x > self.x2 {
            self.x2 = x;
        }
        if y > self.y2 {
            self.y2 = y;
        }
    }

    pub fn expand_pts(&mut self, pts: &[crate::milgraphics::Cp]) {
        for p in pts {
            self.expand(p.x, p.y);
        }
    }

    pub fn pad(&mut self, amount: f64) {
        if self.is_empty() {
            return;
        }
        self.x1 -= amount;
        self.y1 -= amount;
        self.x2 += amount;
        self.y2 += amount;
    }

    pub fn merge(&mut self, other: &BBox) {
        if other.x1 < self.x1 {
            self.x1 = other.x1;
        }
        if other.y1 < self.y1 {
            self.y1 = other.y1;
        }
        if other.x2 > self.x2 {
            self.x2 = other.x2;
        }
        if other.y2 > self.y2 {
            self.y2 = other.y2;
        }
    }
}
